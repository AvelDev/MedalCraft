// Accounts of the community: joining, profile, export and removal.
import { randomBytes } from "node:crypto";
import { AppwriteError, type Backend, type Filter, type Row } from "./appwrite.ts";
import { ACCOUNTS, avatar, hash, inviteId, nick, nickKey, suggestNick, TERMS } from "./rules.ts";

const HOUR = 3_600_000;
const DAY = 24 * HOUR;
/** Longer than the oldest backup, which must not bring an account back. */
const REMEMBER_DELETED = 35 * DAY;

export type Answer = { status: number; body: Record<string, unknown> };
const ok = (body: Record<string, unknown> = {}): Answer => ({ status: 200, body });
const no = (status: number, error: string): Answer => ({ status, body: { error } });
const is = (e: unknown, status: number) => e instanceof AppwriteError && e.status === status;
const time = (ms: number) => new Date(ms).toISOString();

const profileOf = (row: Row) => ({
  state: "active",
  nick: row.nick,
  avatar: row.avatar ?? null,
  created_at: row.created_at,
});

/** False when the account has used up its share. The counter disappears after the period. */
async function allowed(db: Backend, user: string, what: string, max: number, period: number, now: number) {
  const window = Math.floor(now / period);
  const id = hash(`${what}:${user}:${window}`);
  for (let attempt = 0; attempt < 3; attempt += 1) {
    try {
      await db.increment("counters", id, "count", max);
      return true;
    } catch (e) {
      if (is(e, 400)) return false;
      if (!is(e, 404)) throw e;
    }
    try {
      await db.create("counters", id, { count: 1, expires_at: time((window + 1) * period) });
      return true;
    } catch (e) {
      // Another request was first.
      if (!is(e, 409)) throw e;
    }
  }
  return false;
}

async function me(db: Backend, user: string): Promise<Answer> {
  const row = await db.row("profiles", user);
  if (row) return ok(profileOf(row));
  if (await db.row("deletions", user)) return no(410, "deleted");
  const account = await db.user(user);
  return account ? ok({ state: "new", suggested_nick: suggestNick(account.name) }) : no(410, "deleted");
}

async function join(db: Backend, user: string, body: Record<string, unknown>, now: number): Promise<Answer> {
  const name = nick(body.nick);
  if (body.adult !== true) return no(400, "too_young");
  if (body.terms !== TERMS) return no(400, "terms_changed");
  if (!name) return no(400, "nick_invalid");
  const invite = inviteId(body.invite);
  if (!invite) return no(400, "invite_invalid");
  if (await db.row("deletions", user)) return no(410, "deleted");
  if (!(await allowed(db, user, "join", 20, HOUR, now))) return no(429, "too_often");

  for (let attempt = 0; attempt < 5; attempt += 1) {
    // Read first only to name the problem. The limits hold because of the bounds in the transaction.
    const [profile, seats, ticket] = await Promise.all([
      db.row("profiles", user), db.row("counters", "accounts"), db.row("invites", invite),
    ]);
    if (profile) return ok(profileOf(profile));
    if (!ticket || String(ticket.expires_at) < time(now)) return no(400, "invite_invalid");
    if (Number(ticket.uses_left) < 1) return no(409, "invite_used");
    if (Number(seats?.count) >= ACCOUNTS) return no(409, "full");
    try {
      await db.commit([
        { action: "decrement", table: "invites", row: invite, data: { column: "uses_left", value: 1, min: 0 } },
        { action: "increment", table: "counters", row: "accounts", data: { column: "count", value: 1, max: ACCOUNTS } },
        {
          action: "create", table: "profiles", row: user,
          data: { nick: name, nick_key: nickKey(name), terms: TERMS, created_at: time(now) },
        },
      ]);
      return ok({ state: "active", nick: name, avatar: null, created_at: time(now) });
    } catch (e) {
      // 409: something changed meanwhile, or the nick is taken. 400: a bound was reached. Nothing was written.
      if (!is(e, 409) && !is(e, 400)) throw e;
      if (await nickTaken(db, name)) return no(409, "nick_taken");
    }
    await new Promise((r) => setTimeout(r, 50 + Math.random() * 200));
  }
  return no(503, "busy");
}

/** The index refuses a repeated key; this only tells it from other conflicts. */
async function nickTaken(db: Backend, name: string) {
  return (await db.find("profiles", { equal: ["nick_key", nickKey(name)] })).length > 0;
}

async function rename(db: Backend, user: string, body: Record<string, unknown>, now: number): Promise<Answer> {
  const name = nick(body.nick);
  if (!name) return no(400, "nick_invalid");
  const row = await db.row("profiles", user);
  if (!row) return no(404, "no_profile");
  if (row.nick === name) return ok(profileOf(row));
  if (!(await allowed(db, user, "nick", 5, DAY, now))) return no(429, "too_often");
  try {
    await db.update("profiles", user, { nick: name, nick_key: nickKey(name) });
  } catch (e) {
    if (is(e, 409)) return no(409, "nick_taken");
    throw e;
  }
  return ok(profileOf({ ...row, nick: name }));
}

async function setAvatar(db: Backend, user: string, image: unknown, now: number): Promise<Answer> {
  const row = await db.row("profiles", user);
  if (!row) return no(404, "no_profile");
  let id: string | null = null;
  if (image !== null) {
    const bytes = avatar(image);
    if (!bytes) return no(400, "avatar_invalid");
    if (!(await allowed(db, user, "avatar", 20, DAY, now))) return no(429, "too_often");
    // Random: from task 6.4 knowing it will be enough to see the picture.
    id = randomBytes(16).toString("hex");
    await db.saveFile(id, bytes);
  }
  await db.update("profiles", user, { avatar: id });
  if (row.avatar) await db.removeFile(String(row.avatar));
  return ok(profileOf({ ...row, avatar: id }));
}

async function getAvatar(db: Backend, user: string): Promise<Answer> {
  const row = await db.row("profiles", user);
  const bytes = row?.avatar ? await db.file(String(row.avatar)) : null;
  return bytes ? ok({ image: Buffer.from(bytes).toString("base64") }) : no(404, "no_avatar");
}

async function exportData(db: Backend, user: string, now: number): Promise<Answer> {
  if (!(await allowed(db, user, "export", 10, DAY, now))) return no(429, "too_often");
  const [account, profile, sessions] = await Promise.all([db.user(user), db.row("profiles", user), db.sessions(user)]);
  if (!account) return no(410, "deleted");
  const picture = profile?.avatar ? await db.file(String(profile.avatar)) : null;
  return ok({
    exported_at: time(now),
    account: { id: account.$id, name: account.name, email: account.email, created_at: account.registration },
    profile: profile && {
      nick: profile.nick, terms: profile.terms, created_at: profile.created_at,
      avatar_jpeg_base64: picture && Buffer.from(picture).toString("base64"),
    },
    sessions: sessions.map((s) => ({
      created_at: s.$createdAt, expires_at: s.expire, ip: s.ip, system: s.osName, client: s.clientName, country: s.countryName,
      provider: s.provider, provider_account: s.providerUid,
    })),
  });
}

/** Every step can be repeated, so the hourly job finishes what an error interrupted. */
export async function remove(db: Backend, user: string, now: number) {
  if (!(await db.row("deletions", user))) {
    try {
      await db.create("deletions", user, { created_at: time(now), done: false });
    } catch (e) {
      if (!is(e, 409)) throw e;
    }
  }
  for (let attempt = 0; ; attempt += 1) {
    const profile = await db.row("profiles", user);
    if (!profile) break;
    if (profile.avatar) await db.removeFile(String(profile.avatar));
    try {
      await db.commit([
        { action: "delete", table: "profiles", row: user },
        { action: "decrement", table: "counters", row: "accounts", data: { column: "count", value: 1, min: 0 } },
      ]);
    } catch (e) {
      if (attempt >= 4 || (!is(e, 409) && !is(e, 404))) throw e;
      await new Promise((r) => setTimeout(r, 50 + Math.random() * 200));
    }
  }
  // Takes the sessions, the link to Discord and the e-mail address along.
  await db.removeUser(user);
  await db.update("deletions", user, { done: true });
}

/** `user` comes from the header that Appwrite sets, never from the request of the client. */
export async function handle(
  db: Backend, user: string, method: string, path: string, body: Record<string, unknown>, now = Date.now(),
): Promise<Answer> {
  if (!user) return no(401, "signed_out");
  switch (`${method} ${path}`) {
    case "GET /me": return me(db, user);
    case "POST /join": return join(db, user, body, now);
    case "PATCH /me": return rename(db, user, body, now);
    case "PUT /avatar": return setAvatar(db, user, body.image ?? "", now);
    case "DELETE /avatar": return setAvatar(db, user, null, now);
    case "GET /avatar": return getAvatar(db, user);
    case "GET /export": return exportData(db, user, now);
    case "DELETE /me":
      await remove(db, user, now);
      return ok();
    default: return no(404, "unknown_operation");
  }
}

/** Runs every hour. `everything` also looks for what no table points at, twice a day. */
export async function clean(db: Backend, everything: boolean, now = Date.now()) {
  const done = { deleted: 0, expired: 0, abandoned: 0, failed: 0 };
  const each = async <T>(items: T[], count: "deleted" | "expired" | "abandoned", action: (item: T) => Promise<unknown>) => {
    for (const item of items) {
      try {
        await action(item);
        done[count] += 1;
      } catch (e) {
        // One bad row must not hold up the others; the next hour tries again.
        done.failed += 1;
        console.error(`${count}: ${e instanceof AppwriteError ? e.type : e}`);
      }
    }
  };
  await each(await db.find("deletions", { equal: ["done", false] }), "deleted", (d) => remove(db, d.$id, now));
  for (const [table, filter] of [
    ["deletions", { equal: ["done", true], before: ["created_at", time(now - REMEMBER_DELETED)] }],
    ["counters", { before: ["expires_at", time(now)] }],
    ["invites", { before: ["expires_at", time(now)] }],
  ] satisfies [string, Filter][]) {
    await each(await db.find(table, filter), "expired", (row) => db.remove(table, row.$id));
  }
  // Addresses of people are not kept longer than needed. The limit leaves time for the rest.
  for (let page = 0; page < 10; page += 1) {
    const calls = await db.calls(time(now - HOUR));
    await each(calls, "expired", (c) => db.removeCall(c.$id));
    if (calls.length < 100) break;
  }
  if (!everything) return done;

  // People who signed in and never joined.
  const lonely: string[] = [];
  for await (const user of all(db.users.bind(db))) {
    if (Date.parse(user.registration) < now - DAY && !(await db.row("profiles", user.$id))) lonely.push(user.$id);
  }
  await each(lonely, "abandoned", (id) => db.removeUser(id));
  // Pictures left by two changes at the same time. A new one gets a while to appear in the profile.
  const loose: string[] = [];
  for await (const file of all(db.files.bind(db))) {
    if (Date.parse(file.$createdAt) > now - HOUR / 6) continue;
    if (!(await db.find("profiles", { equal: ["avatar", file.$id] })).length) loose.push(file.$id);
  }
  await each(loose, "abandoned", (id) => db.removeFile(id));
  return done;
}

async function* all<T extends { $id: string }>(list: (after: string | null) => Promise<T[]>) {
  let last: string | null = null;
  do {
    const items: T[] = await list(last);
    yield* items;
    last = items.length === 100 ? items.at(-1)!.$id : null;
  } while (last);
}
