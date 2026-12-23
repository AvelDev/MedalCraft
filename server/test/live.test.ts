// Against the local server: npm run local -- up, node scripts/project.ts, npm run deploy, then npm run test:live.
// It uses invented people and removes them.
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { after, before, test } from "node:test";
import { BUCKET, DATABASE } from "../src/appwrite.ts";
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
const count = async () => Number((await admin.row("counters", "accounts"))!.count);

before(async () => {
  seats = await count();
});
after(async () => {
  for (const p of people) {
    await admin.remove("profiles", p);
    await admin.remove("deletions", p);
    for (const what of ["join", "nick", "avatar", "export"]) {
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
  const nickOf = async (who: string) => (await admin.row("profiles", who))!.nick;
  const mine = await nickOf(me.id);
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
