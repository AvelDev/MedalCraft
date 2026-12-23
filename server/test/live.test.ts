// Against the local server: npm run local -- up, node scripts/project.ts, npm run deploy, then npm run test:live.
// It uses invented people and removes them.
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { after, before, test } from "node:test";
import { handle } from "../src/accounts.ts";
import { Appwrite, BUCKET, DATABASE } from "../src/appwrite.ts";
import { forget } from "../src/friends.ts";
import { ACCOUNTS, hash, inviteId, TERMS } from "../src/rules.ts";
import { NO_SERVICES, NO_SIGN_IN, TABLES } from "../schema.ts";
import { need, project } from "../scripts/env.ts";
import { person, start } from "./oidc.ts";
import { jpeg } from "./memory.ts";

const url = need("MEDALCRAFT_URL");
const id = need("MEDALCRAFT_PROJECT");
const admin = project();
const people: string[] = [];
const invites: string[] = [];
let seats = 0;

type Reply = { status: number; body: any };
async function ask(method: string, path: string, session = "", body?: unknown, more: Record<string, string> = {}): Promise<Reply> {
  const r = await fetch(url + path, {
    method,
    headers: {
      "x-appwrite-project": id, ...(session && { "x-appwrite-session": session }),
      ...(body !== undefined && !(body instanceof FormData) && { "content-type": "application/json" }), ...more,
    },
    ...(body !== undefined && { body: body instanceof FormData ? body : JSON.stringify(body) }),
  });
  const text = await r.text();
  try {
    return { status: r.status, body: JSON.parse(text) };
  } catch {
    return { status: r.status, body: text };
  }
}

/** What the application does. */
async function api(session: string, method: string, path: string, body?: unknown, headers = {}): Promise<Reply> {
  const r = await ask("POST", "/functions/api/executions", session, { method, path, body: JSON.stringify(body ?? {}), headers });
  assert.equal(r.status, 201, JSON.stringify(r.body));
  return { status: r.body.responseStatusCode, body: JSON.parse(r.body.responseBody) };
}

/** The session comes only as a cookie. */
async function enter(userId: string, secret: string) {
  const r = await fetch(`${url}/account/sessions/token`, {
    method: "POST", headers: { "content-type": "application/json", "x-appwrite-project": id }, body: JSON.stringify({ userId, secret }),
  });
  assert.equal(r.status, 201, await r.clone().text());
  const cookie = r.headers.getSetCookie().find((c) => c.startsWith(`a_session_${id}=`))!;
  return decodeURIComponent(cookie.slice(cookie.indexOf("=") + 1, cookie.indexOf(";")));
}

async function someone() {
  const user = await admin.call<{ $id: string }>("POST", "/users", { userId: "unique()", name: "Test" });
  people.push(user.$id);
  const token = await admin.call<{ secret: string }>("POST", `/users/${user.$id}/tokens`, {});
  return { id: user.$id, session: await enter(user.$id, token.secret) };
}

async function invitation(uses = 1) {
  const code = randomBytes(10).toString("hex");
  invites.push(inviteId(code)!);
  await admin.create("invites", inviteId(code)!, { uses_left: uses, expires_at: new Date(Date.now() + 3_600_000).toISOString() });
  return code;
}
const nick = () => `t${randomBytes(6).toString("hex")}`;
const form = async (invite?: string, name = nick()) => ({ nick: name, invite: invite ?? (await invitation()), adult: true, terms: TERMS });
async function member() {
  const who = await someone();
  assert.equal((await api(who.session, "POST", "/join", await form())).status, 200);
  return who;
}
const nickOf = async (who: { id: string }) => String((await admin.row("profiles", who.id))!.nick);
const seen = async (who: { session: string }) => (await api(who.session, "GET", "/friends")).body.people as any[];
const invite = async (from: { session: string }, to: { id: string }) => api(from.session, "POST", "/friends", { nick: await nickOf(to) });
const act = (who: { session: string }, action: string, id: string) => api(who.session, "PATCH", "/friends", { action, id });
const between = async (a: { id: string }, b: { id: string }) => admin.row("relations", hash(`relation:${[a.id, b.id].sort()}`));
async function friends() {
  const [a, b] = [await member(), await member()];
  await invite(a, b);
  const { id } = (await seen(b))[0];
  assert.equal((await act(b, "accept", id)).body.person.state, "friend");
  return { a, b, id };
}
const count = async () => Number((await admin.row("counters", "accounts"))!.count);

before(async () => {
  seats = await count();
});
after(async () => {
  for (const p of people) {
    await forget(admin, p);
    await admin.remove("profiles", p);
    await admin.remove("deletions", p);
    for (const what of ["join", "nick", "avatar", "export", "friends", "invite", "relation", "status"]) {
      for (const period of [3_600_000, 86_400_000]) await admin.remove("counters", hash(`${what}:${p}:${Math.floor(Date.now() / period)}`));
    }
    await admin.removeUser(p);
  }
  for (const i of invites) await admin.remove("invites", i);
  await admin.update("counters", "accounts", { count: seats });
});

test("the browser returns to any port of this computer, with the state, and the secret works once", async () => {
  const provider = await start();
  try {
    provider.as(person("Zażółć Gęślą"));
    const cookies = new Map<string, string>();
    const open = async (address: string) => {
      const cookie = [...cookies].map(([k, v]) => `${k}=${v}`).join("; ");
      const r = await fetch(address, { redirect: "manual", headers: { cookie } });
      for (const c of r.headers.getSetCookie()) {
        const [pair] = c.split(";");
        cookies.set(pair!.slice(0, pair!.indexOf("=")), pair!.slice(pair!.indexOf("=") + 1));
      }
      return r;
    };
    const begin = (back: string) =>
      `${url}/account/tokens/oauth2/oidc?${new URLSearchParams({ project: id, success: back, failure: back, state: "stan-1" })}`;
    assert.equal((await open(begin("http://example.com:5/"))).status, 400);
    for (const host of ["127.0.0.1:53187", "localhost:41234"]) {
      let address = begin(`http://${host}/`);
      while (!address.startsWith(`http://${host}/`)) address = (await open(address)).headers.get("location")!;
      const back = new URL(address).searchParams;
      assert.equal(back.get("state"), "stan-1");
      const token = { userId: back.get("userId"), secret: back.get("secret") };
      if (!people.includes(token.userId!)) people.push(token.userId!);
      assert.equal((await ask("POST", "/account/sessions/token", "", token)).status, 201);
      assert.equal((await ask("POST", "/account/sessions/token", "", token)).status, 401);
    }
    provider.refuse(true);
    let address = begin("http://127.0.0.1:5/");
    while (!address.startsWith("http://127.0.0.1:5/")) address = (await open(address)).headers.get("location")!;
    const back = new URL(address).searchParams;
    assert.equal(back.get("state"), "stan-1");
    assert.ok(back.get("error"));
  } finally {
    await provider.stop();
  }
});

test("there is no other way to get an account", async () => {
  const account = { userId: "unique()", email: `${nick()}@example.com`, password: "Haslo-12345-haslo" };
  for (const [path, body] of [
    ["/account", account], ["/account/sessions/email", account], ["/account/sessions/anonymous", {}],
    ["/account/tokens/email", account], ["/account/tokens/magic-url", account], ["/account/tokens/phone", { userId: "unique()", phone: "+48500100200" }],
  ] as const) {
    const r = await ask("POST", path, "", body);
    assert.ok(r.status >= 400 && r.body.type === "user_auth_method_unsupported", `${path}: ${r.status} ${r.body.type}`);
  }
  const { session } = await someone();
  assert.ok((await ask("POST", "/account/jwts", session, {})).status >= 400);
});

test("tables and files refuse direct requests, also when the services are open", async () => {
  const who = await member();
  await api(who.session, "PUT", "/avatar", { image: jpeg() });
  const picture = String((await admin.row("profiles", who.id))!.avatar);
  const attempts = async (session: string) => {
    const file = new FormData();
    file.set("fileId", "unique()");
    file.set("file", new Blob([Buffer.from(jpeg(), "base64")]), "a.jpg");
    const files = `/storage/buckets/${BUCKET}/files`;
    const list: [string, string, unknown?][] = [
      ["GET", files], ["GET", `${files}/${picture}`], ["GET", `${files}/${picture}/view`], ["GET", `${files}/${picture}/download`],
      ["GET", `${files}/${picture}/preview`], ["DELETE", `${files}/${picture}`], ["POST", files, file],
      ["GET", `/users/${who.id}`], ["GET", "/users"], ["GET", "/tablesdb"],
    ];
    for (const t of TABLES) {
      for (const rows of [`/tablesdb/${DATABASE}/tables/${t.id}/rows`, `/databases/${DATABASE}/collections/${t.id}/documents`]) {
        const [key, name] = rows.startsWith("/tablesdb") ? ["rowId", "rows"] : ["documentId", "documents"];
        list.push(
          ["GET", rows], ["GET", `${rows}/${who.id}`], ["PATCH", `${rows}/${who.id}`, { data: { nick: "zmieniony" } }],
          ["DELETE", `${rows}/${who.id}`], ["POST", rows, { [key!]: "unique()", data: { done: true } }], ["PUT", rows, { [name!]: [] }],
        );
      }
    }
    for (const [method, path, body] of list) {
      const r = await ask(method, path, session, body);
      assert.ok(r.status === 401 || r.status === 403 || r.status === 404, `${method} ${path}: ${r.status} ${JSON.stringify(r.body).slice(0, 200)}`);
      assert.ok(!JSON.stringify(r.body).includes("nick_key"));
    }
    const graph = await ask("POST", "/graphql", session, { query: "{ accountGet { _id } }" });
    assert.ok(graph.status >= 400);
    return list.length;
  };
  const other = await someone();
  for (const session of ["", who.session, other.session]) await attempts(session);
  // Permissions alone must hold too. The services close again whatever happens.
  const services = ["tablesdb", "databases", "storage", "users"];
  try {
    for (const s of services) await admin.call("PATCH", `/project/services/${s}`, { enabled: true });
    for (const session of ["", who.session, other.session]) await attempts(session);
  } finally {
    for (const s of services) await admin.call("PATCH", `/project/services/${s}`, { enabled: false });
  }
  assert.ok(await admin.file(picture));
  assert.notEqual((await admin.row("profiles", who.id))!.nick, "zmieniony");
});

test("the settings of the project match the schema", async () => {
  const p = await admin.call<any>("GET", "/project");
  const off = (list: any[], ids: string[]) => ids.filter((i) => list.find((x) => x.$id === i)?.enabled !== false);
  assert.deepEqual(off(p.authMethods, NO_SIGN_IN), []);
  assert.deepEqual(off(p.services, NO_SERVICES), []);
});

test("only a signed-in account runs `api`, and nobody runs `jobs`", async () => {
  assert.equal((await ask("POST", "/functions/api/executions", "", { path: "/me", method: "GET" })).status, 401);
  assert.equal((await ask("POST", "/functions/api/executions", "bm90aGluZw==", { path: "/me", method: "GET" })).status, 401);
  const { session } = await someone();
  assert.equal((await ask("POST", "/functions/jobs/executions", session, { path: "/all" })).status, 401);
});

test("a forged identity is ignored", async () => {
  const [me, victim] = [await member(), await member()];
  const mine = await nickOf(me);
  const forged = { "x-appwrite-user-id": victim.id, "X-Appwrite-User-Id": victim.id, "x-appwrite-key": "x", "x-appwrite-trigger": "schedule" };
  // Appwrite refuses such headers in the request for the function and overwrites those of the request itself.
  const call = { path: "/me", method: "GET", body: JSON.stringify({ user: victim.id, userId: victim.id }) };
  for (const [name, value] of Object.entries(forged)) {
    assert.equal((await ask("POST", "/functions/api/executions", me.session, { ...call, headers: { [name]: value } })).status, 400);
  }
  const outside = await ask("POST", "/functions/api/executions", me.session, call, { "x-appwrite-user-id": victim.id });
  assert.equal(JSON.parse(outside.body.responseBody).nick, mine);
  assert.equal((await api(me.session, "GET", `/me?user=${victim.id}`)).body.nick ?? mine, mine);
  await api(me.session, "DELETE", "/me", { user: victim.id });
  assert.ok(await admin.row("profiles", victim.id));
  assert.equal(await admin.row("profiles", me.id), null);
});

test("the last use of an invitation goes to one person", async () => {
  const crowd = await Promise.all(Array.from({ length: 6 }, someone));
  const invite = await invitation();
  const before = await count();
  const answers = await Promise.all(crowd.map(async (p) => api(p.session, "POST", "/join", await form(invite))));
  assert.equal(answers.filter((a) => a.status === 200).length, 1, JSON.stringify(answers));
  for (const a of answers) if (a.status !== 200) assert.equal(a.body.error, "invite_used");
  assert.equal(await count(), before + 1);
  assert.equal((await admin.row("invites", inviteId(invite)!))!.uses_left, 0);
  const late = await someone();
  assert.equal((await api(late.session, "POST", "/join", await form(invite))).body.error, "invite_used");
});

test("the last place goes to one person and the others keep their invitations", async () => {
  const crowd = await Promise.all(Array.from({ length: 6 }, someone));
  const before = await count();
  const forms = await Promise.all(crowd.map(() => form()));
  await admin.update("counters", "accounts", { count: ACCOUNTS - 1 });
  try {
    const answers = await Promise.all(crowd.map((p, i) => api(p.session, "POST", "/join", forms[i])));
    assert.equal(answers.filter((a) => a.status === 200).length, 1, JSON.stringify(answers));
    for (const [i, a] of answers.entries()) {
      if (a.status === 200) continue;
      assert.equal(a.body.error, "full");
      assert.equal((await admin.row("invites", inviteId(forms[i]!.invite)!))!.uses_left, 1);
    }
    assert.equal(await count(), ACCOUNTS);
  } finally {
    await admin.update("counters", "accounts", { count: before + 1 });
  }
});

test("a nick wanted by many goes to one person", async () => {
  const crowd = await Promise.all(Array.from({ length: 4 }, someone));
  const name = nick();
  const answers = await Promise.all(crowd.map(async (p) => api(p.session, "POST", "/join", await form(undefined, name))));
  assert.equal(answers.filter((a) => a.status === 200).length, 1, JSON.stringify(answers));
  for (const a of answers) if (a.status !== 200) assert.equal(a.body.error, "nick_taken");
});

test("removal leaves nothing but the identifier, and the session ends", async () => {
  const who = await member();
  await api(who.session, "PUT", "/avatar", { image: jpeg() });
  const picture = String((await admin.row("profiles", who.id))!.avatar);
  const data = (await api(who.session, "GET", "/export")).body;
  assert.equal(data.profile.avatar_jpeg_base64, jpeg());
  assert.ok(data.sessions[0].ip);
  const before = await count();
  assert.equal((await api(who.session, "DELETE", "/me")).status, 200);
  assert.equal(await admin.user(who.id), null);
  assert.equal(await admin.row("profiles", who.id), null);
  assert.equal(await admin.file(picture), null);
  assert.equal(await count(), before - 1);
  assert.equal((await ask("GET", "/account", who.session)).status, 401);
  assert.equal((await ask("POST", "/functions/api/executions", who.session, { path: "/me", method: "GET" })).status, 401);
});

test("the hourly job finishes a removal that was interrupted", async () => {
  const who = await member();
  await admin.create("deletions", who.id, { created_at: new Date().toISOString(), done: false });
  const run = await admin.call<any>("POST", "/functions/jobs/executions", { path: "/", method: "POST" });
  assert.equal(run.responseStatusCode, 200, JSON.stringify(run));
  assert.equal(JSON.parse(run.responseBody).failed, 0);
  assert.equal(await admin.user(who.id), null);
  assert.equal(await admin.row("profiles", who.id), null);
});

test("relations belong to two people; nobody else reads or changes them, whoever they claim to be", async () => {
  const { a, b, id } = await friends();
  const stranger = await member();
  assert.deepEqual(await seen(stranger), []);
  for (const action of ["accept", "decline", "cancel", "remove", "block", "unblock"]) {
    const forged = await api(stranger.session, "PATCH", "/friends", { action, id, user: a.id, userId: a.id, from: a.id });
    assert.deepEqual([forged.status, forged.body.error], [404, "gone"], action);
  }
  await api(stranger.session, "PUT", "/status", { game: "Obca", user: a.id, userId: a.id });
  assert.equal(await admin.row("status", a.id), null);
  assert.equal((await admin.row("status", stranger.id))!.game, "Obca");
  await api(stranger.session, "DELETE", "/status", { user: a.id });
  const waiting = await member();
  await invite(waiting, a);
  const theirs = (await seen(waiting))[0].id;
  for (const action of ["accept", "decline", "cancel"]) assert.equal((await act(b, action, theirs)).status, 404);
  // The invited one cannot be made a friend by the one who invites.
  assert.equal((await act(waiting, "accept", theirs)).status, 404);
  assert.equal((await between(a, b))!.link, "friends");
  assert.ok(["one", "two"].includes(String((await between(waiting, a))!.link)));
  // Nobody learns the identifier of another account.
  assert.ok(!JSON.stringify([await seen(a), await seen(b), await seen(waiting)]).match(new RegExp([a.id, b.id, waiting.id].join("|"))));
});

test("simultaneous invitations of two people make one friendship", async () => {
  const [a, b] = [await member(), await member()];
  for (let i = 0; i < 4; i += 1) {
    const answers = await Promise.all([invite(a, b), invite(b, a)]);
    assert.ok(answers.every((r) => r.status === 200), JSON.stringify(answers));
    const [row] = [await between(a, b)];
    assert.equal(row!.link, "friends");
    assert.deepEqual([(await seen(a)).length, (await seen(b)).length], [1, 1]);
    assert.equal((await act(a, "remove", row!.$id)).status, 200);
  }
});

test("a block during a friendship and with an invitation waiting, also at the same time as an answer", async () => {
  const { a, b, id } = await friends();
  await api(b.session, "PUT", "/status", { game: "Tajna gra" });
  assert.deepEqual((await seen(a)).map((p) => [p.online, p.game]), [[true, "Tajna gra"]]);
  assert.equal((await act(b, "block", id)).status, 200);
  assert.deepEqual(await seen(a), []);
  for (const action of ["block", "unblock", "remove", "accept"]) assert.deepEqual((await act(a, action, id)).body, { error: "gone" });
  const again = await invite(a, b);
  assert.deepEqual([again.status, again.body.person.state], [200, "sent"]);
  assert.deepEqual((await seen(b)).map((p) => p.state), ["blocked"]);
  assert.equal((await act(b, "accept", id)).status, 404);
  assert.ok(!JSON.stringify([(await seen(a)), (await api(a.session, "GET", "/export")).body]).match(/block|Tajna/));

  for (let i = 0; i < 4; i += 1) {
    const [c, d] = [await member(), await member()];
    await invite(c, d);
    const row = (await seen(d))[0].id;
    const [accepted, blocked] = await Promise.all([act(d, "accept", row), act(d, "block", row), act(c, "cancel", row)]);
    const after = await between(c, d);
    // Whoever was first, a block that was confirmed holds and leaves no friend.
    if (blocked.status === 200) assert.ok(after && (after.one_blocks || after.two_blocks) && after.link !== "friends", JSON.stringify([accepted, after]));
    assert.deepEqual((await seen(c)).filter((p) => p.state === "friend"), []);
  }
});

test("the status leaves the server when it is switched off, and expires by itself", async () => {
  const { a, b } = await friends();
  const online = async () => (await seen(a)).map((p) => [p.online, p.game])[0];
  assert.equal(await admin.row("status", b.id), null);
  await api(b.session, "PUT", "/status", { game: "Gra 1" });
  assert.deepEqual(await online(), [true, "Gra 1"]);
  assert.equal((await api(b.session, "DELETE", "/status")).status, 200);
  assert.equal(await admin.row("status", b.id), null);
  assert.deepEqual(await online(), [false, null]);
  await api(b.session, "PUT", "/status", { game: "Gra 2" });
  assert.equal((await api(b.session, "PUT", "/status", { game: "Gra 3" })).body.error, "too_often");
  const life = Date.parse(String((await admin.row("status", b.id))!.expires_at)) - Date.now();
  assert.ok(life > 13 * 60_000 && life <= 15 * 60_000, String(life));
  await admin.update("status", b.id, { expires_at: new Date(Date.now() - 1000).toISOString() });
  assert.deepEqual(await online(), [false, null]);
  const run = await admin.call<any>("POST", "/functions/jobs/executions", { path: "/", method: "POST" });
  assert.equal(JSON.parse(run.responseBody).failed, 0);
  assert.equal(await admin.row("status", b.id), null);
});

test("the export has friends and the status, and removal takes them away", async () => {
  const { a, b } = await friends();
  await api(a.session, "PUT", "/status", { game: "Gra" });
  const data = (await api(a.session, "GET", "/export")).body;
  assert.deepEqual([data.relations[0].nick, data.relations[0].state, data.status.game], [await nickOf(b), "friend", "Gra"]);
  assert.equal((await api(a.session, "DELETE", "/me")).status, 200);
  assert.equal(await between(a, b), null);
  assert.equal(await admin.row("status", a.id), null);
  assert.deepEqual(await seen(b), []);
});

/** Counts like the bill: rows read (one for an empty answer) and operations that write. */
class Counted extends Appwrite {
  reads = 0;
  writes = 0;
  override async call<T>(method: string, path: string, body?: any): Promise<T> {
    const answer = await super.call<any>(method, path, body);
    if (path.endsWith("/operations")) this.writes += body.operations.length;
    else if (path.includes("/tables/") && method === "GET") this.reads += Math.max(1, answer.rows?.length ?? 1);
    else if (path.includes("/tables/")) this.writes += 1;
    return answer;
  }
}

test("operations cost what docs/server.md says", async (t) => {
  const FRIENDS = 10;
  const db = new Counted(url, id, need("MEDALCRAFT_KEY"));
  const me = await member();
  const others = await Promise.all(Array.from({ length: FRIENDS + 1 }, member));
  const cost = async (name: string, max: [number, number], who: { id: string }, method: string, path: string, body = {}, now = Date.now()) => {
    [db.reads, db.writes] = [0, 0];
    const answer = await handle(db, who.id, method, path, body, now);
    assert.equal(answer.status, 200, `${name}: ${JSON.stringify(answer.body)}`);
    t.diagnostic(`${name}: ${db.reads} reads, ${db.writes} writes`);
    assert.ok(db.reads <= max[0] && db.writes <= max[1], `${name}: ${db.reads}/${db.writes}`);
    return answer.body as any;
  };
  const ids: string[] = [];
  for (const o of others) {
    const { person } = (await handle(db, me.id, "POST", "/friends", { nick: await nickOf(o) })).body as any;
    ids.push(person.id);
    if (ids.length > FRIENDS) break;
    await handle(db, o.id, "PATCH", "/friends", { action: "accept", id: person.id });
  }
  const last = others.at(-1)!;
  await cost("cancel", [2, 3], me, "PATCH", "/friends", { action: "cancel", id: ids.at(-1) });
  await cost("list, 10 friends offline", [22, 1], me, "GET", "/friends");
  for (const o of others.slice(0, 3)) await cost("status, first", [1, 2], o, "PUT", "/status", { game: "Gra" });
  await cost("status, next", [1, 1], others[0]!, "PUT", "/status", { game: "Gra" }, Date.now() + 600_000);
  await cost("list, 10 friends, 3 online", [24, 1], me, "GET", "/friends");
  await cost("invite", [13, 2], me, "POST", "/friends", { nick: await nickOf(last) });
  await cost("accept", [16, 3], last, "PATCH", "/friends", { action: "accept", id: ids.at(-1) });
  await cost("block", [3, 3], last, "PATCH", "/friends", { action: "block", id: ids.at(-1) });
  await cost("status off", [0, 1], others[0]!, "DELETE", "/status");
});
