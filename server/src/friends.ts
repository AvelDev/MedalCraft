// Friends, invitations, blocks and the status. Who sees what is decided only here.
import type { Backend, Operation, Row } from "./appwrite.ts";
import { type Answer, allowed, DAY, is, no, ok, pause, time } from "./common.ts";
import { FRIENDS, game, hash, nick, nickKey, RECEIVED, SENT, STATUS_LIFE, STATUS_PAUSE } from "./rules.ts";

type Side = "one" | "two";
type Relation = {
  one_id: string; two_id: string; link: "none" | "friends" | Side; one_blocks: boolean; two_blocks: boolean;
  one_label: string | null; two_label: string | null; version: number; changed_at: string;
};
type State = "friend" | "sent" | "received" | "blocked" | "none";
type Action = "invite" | "accept" | "decline" | "cancel" | "remove" | "block" | "unblock";

const relation = (row: Row) => row as unknown as Relation;
const sideOf = (r: Relation, user: string): Side | null => (r.one_id === user ? "one" : r.two_id === user ? "two" : null);
const across = (side: Side): Side => (side === "one" ? "two" : "one");
const pairOf = (a: string, b: string) => (a < b ? [a, b] : [b, a]) as [string, string];

/** What one of the two may know. A block by the other person looks exactly like nothing, or like an invitation without an answer. */
export function stateFor(r: Relation, me: Side): State {
  if (r[`${me}_blocks`]) return "blocked";
  if (r.link === "friends") return "friend";
  if (r.link === me) return "sent";
  return r.link === across(me) ? "received" : "none";
}

/** The relation after an action, or the reason against it. */
export function step(r: Relation, me: Side, action: Action): Pick<Relation, "link" | "one_blocks" | "two_blocks"> | string {
  const state = stateFor(r, me);
  const change = (link: Relation["link"], mine = r[`${me}_blocks`]) => ({
    link, one_blocks: me === "one" ? mine : r.one_blocks, two_blocks: me === "two" ? mine : r.two_blocks,
  });
  switch (`${action} ${state}`) {
    case "invite none": return change(me);
    case "invite received": case "accept received": return change("friends");
    case "invite friend": return "already_friends";
    case "invite sent": return "already_sent";
    case "invite blocked": return "blocked_by_you";
    case "decline received": case "cancel sent": case "remove friend": return change("none");
    // The invitation of the other person stays, only hidden: its end would tell about the block.
    case "block received": return change(r.link, true);
    case "block friend": case "block sent": return change("none", true);
    case "unblock blocked": return change(r.link, false);
    default: return "gone";
  }
}

const mine = (user: string) => ({ either: [["one_id", "two_id"], user] as [string[], unknown] });

async function relationsOf(db: Backend, user: string) {
  const rows: Row[] = [];
  for (;;) {
    const page = await db.find("relations", mine(user), rows.at(-1)?.$id);
    rows.push(...page);
    if (page.length < 100) return rows;
  }
}

async function byId(db: Backend, table: string, ids: string[], after?: [string, string]) {
  const found = new Map<string, Row>();
  for (let i = 0; i < ids.length; i += 100) {
    const rows = await db.find(table, { equal: ["$id", ids.slice(i, i + 100)], ...(after && { after }) });
    for (const row of rows) found.set(row.$id, row);
  }
  return found;
}

/** Relations as their one side sees them. With the user as `own` it also tells whether there is a profile. */
async function view(db: Backend, user: string, rows: Row[], now: number, own: string[] = []) {
  const seen = rows.flatMap((row) => {
    const r = relation(row);
    const me = sideOf(r, user);
    const state = me && stateFor(r, me);
    if (!state || state === "none") return [];
    return [{ id: row.$id, state, other: r[`${across(me)}_id`], label: r[`${me}_label`], changed_at: r.changed_at }];
  });
  const friends = seen.filter((s) => s.state === "friend").map((s) => s.other);
  const known = seen.filter((s) => s.state === "friend" || s.state === "received").map((s) => s.other);
  const [profiles, statuses] = await Promise.all([
    byId(db, "profiles", [...own, ...known]), byId(db, "status", friends, ["expires_at", time(now)]),
  ]);
  const people = seen.flatMap(({ id, state, other, label, changed_at }) => {
    // Somebody who has not agreed to anything is shown under the nick from that time.
    const name = state === "friend" || state === "received" ? profiles.get(other)?.nick : label;
    // An account that is just being removed.
    if (!name) return [];
    const status = statuses.get(other);
    return [{ id, state, nick: name, changed_at, ...(state === "friend" && { online: !!status, game: status?.game ?? null }) }];
  });
  return { joined: profiles.has(user), people };
}

export async function list(db: Backend, user: string, now: number): Promise<Answer> {
  if (!(await allowed(db, user, "friends", 200, DAY, now))) return no(429, "too_often");
  const { joined, people } = await view(db, user, await relationsOf(db, user), now, [user]);
  return joined ? ok({ people: people.map(({ changed_at, ...p }) => p) }) : no(404, "no_profile");
}

/** Without a hint that there are invitations from people blocked by the user, or blocks by others. */
export async function exported(db: Backend, user: string, now: number) {
  const { people } = await view(db, user, await relationsOf(db, user), now);
  return people.map(({ nick, state, changed_at }) => ({ nick, state, since: changed_at }));
}

/** The first problem with one more friend or invitation. Two requests at once can pass it by one or two. */
async function full(db: Backend, me: string, other: string, accepting: boolean): Promise<string | null> {
  const count = async (user: string, wanted: (r: Relation, side: Side) => boolean) =>
    (await relationsOf(db, user)).filter((row) => wanted(relation(row), sideOf(relation(row), user)!)).length;
  const friend = (r: Relation) => r.link === "friends";
  if (accepting) {
    if ((await count(me, friend)) >= FRIENDS) return "friends_full";
    return (await count(other, friend)) >= FRIENDS ? "their_friends_full" : null;
  }
  if ((await count(me, (r, side) => r.link === side)) >= SENT) return "sent_full";
  // Together with the hidden ones, so that a block changes nothing here.
  return (await count(other, (r, side) => r.link === across(side))) >= RECEIVED ? "their_inbox_full" : null;
}

/** Reads, decides and writes only if nobody has changed the row meanwhile. */
async function act(db: Backend, user: string, other: string, id: string, action: Action, label: string | null, now: number): Promise<Answer> {
  const [one_id, two_id] = pairOf(user, other);
  const me: Side = user === one_id ? "one" : "two";
  for (let attempt = 0; attempt < 6; attempt += 1) {
    if (attempt) await pause();
    const row = await db.row("relations", id);
    const old: Relation = row ? relation(row) : {
      one_id, two_id, link: "none", one_blocks: false, two_blocks: false, one_label: null, two_label: null, version: 0, changed_at: "",
    };
    const next = step(old, me, action);
    if (typeof next === "string") return no(next === "gone" ? 404 : 409, next);
    if (next.link === "friends" || action === "invite") {
      const problem = await full(db, user, other, next.link === "friends");
      if (problem) return no(409, problem);
    }
    let known = label;
    if (action === "block") {
      // Of a person who has not answered yet only the nick from the invitation is known.
      known = stateFor(old, me) === "sent" ? old[`${me}_label`] : String((await db.row("profiles", other))?.nick ?? "");
      if (!known) return no(404, "gone");
    }
    const data = { ...next, ...(known && { [`${me}_label`]: known }), changed_at: time(now) };
    const checked: Operation = { action: "increment", table: "relations", row: id, data: { column: "version", value: 1, max: old.version + 1 } };
    const empty = next.link === "none" && !next.one_blocks && !next.two_blocks;
    try {
      if (!row) await db.create("relations", id, { ...old, ...data });
      else await db.commit([checked, { action: empty ? "delete" : "update", table: "relations", row: id, ...(!empty && { data }) }]);
    } catch (e) {
      // Changed or removed by somebody else.
      if (is(e, 409) || is(e, 400) || is(e, 404)) continue;
      throw e;
    }
    const { people } = await view(db, user, empty ? [] : [{ $id: id, ...old, ...data }], now);
    const { changed_at, ...person } = people[0] ?? { id, state: "none", changed_at: "" };
    return ok({ person });
  }
  return no(503, "busy");
}

/** The only way to find somebody: the whole nick. */
export async function invite(db: Backend, user: string, body: Record<string, unknown>, now: number): Promise<Answer> {
  const name = nick(body.nick);
  if (!name) return no(400, "nick_invalid");
  if (!(await allowed(db, user, "invite", 30, DAY, now))) return no(429, "too_often");
  const [me, [other]] = await Promise.all([db.row("profiles", user), db.find("profiles", { equal: ["nick_key", nickKey(name)] })]);
  if (!me) return no(404, "no_profile");
  if (!other) return no(404, "no_person");
  if (other.$id === user) return no(400, "yourself");
  return act(db, user, other.$id, hash(`relation:${pairOf(user, other.$id)}`), "invite", String(other.nick), now);
}

const CHANGES = ["accept", "decline", "cancel", "remove", "block", "unblock"];

/** `id` comes from the list. That of other people is as good as none. */
export async function change(db: Backend, user: string, body: Record<string, unknown>, now: number): Promise<Answer> {
  const { id, action } = body;
  if (typeof id !== "string" || !/^[0-9a-f]{36}$/.test(id) || !CHANGES.includes(String(action))) return no(400, "bad_request");
  if (!(await allowed(db, user, "relation", 100, DAY, now))) return no(429, "too_often");
  const row = await db.row("relations", id);
  const me = row && sideOf(relation(row), user);
  if (!me) return no(404, "gone");
  return act(db, user, relation(row)[`${across(me)}_id`], id, action as Action, null, now);
}

export async function share(db: Backend, user: string, body: Record<string, unknown>, now: number): Promise<Answer> {
  const name = game(body.game);
  if (name === undefined) return no(400, "bad_request");
  const data = { game: name, expires_at: time(now + STATUS_LIFE) };
  const old = await db.row("status", user);
  if (old) {
    if (Date.parse(String(old.expires_at)) > now + STATUS_LIFE - STATUS_PAUSE) return no(429, "too_often");
    try {
      await db.update("status", user, data);
      return ok();
    } catch (e) {
      if (!is(e, 404)) throw e;
      // Switched off meanwhile, unless it was the hourly job.
      if (String(old.expires_at) > time(now)) return ok();
    }
  }
  if (!(await db.row("profiles", user))) return no(404, "no_profile");
  if (!(await allowed(db, user, "status", 100, DAY, now))) return no(429, "too_often");
  try {
    await db.create("status", user, data);
  } catch (e) {
    if (!is(e, 409)) throw e;
  }
  return ok();
}

export async function hide(db: Backend, user: string): Promise<Answer> {
  await db.remove("status", user);
  return ok();
}

/** Everything here about an account that goes away. */
export async function forget(db: Backend, user: string) {
  await db.remove("status", user);
  const rows = await relationsOf(db, user);
  for (let i = 0; i < rows.length; i += 10) {
    await Promise.all(rows.slice(i, i + 10).map((row) => db.remove("relations", row.$id)));
  }
}
