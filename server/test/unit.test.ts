import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { clean, handle } from "../src/accounts.ts";
import { ACCOUNTS, avatar, inviteId, nick, nickKey, suggestNick, TERMS } from "../src/rules.ts";
import { TABLES } from "../schema.ts";
import { jpeg, Memory } from "./memory.ts";

const CODE = "ABCDE-FGHJK-MNPQR-STUVW";
const DAY = 86_400_000;
const application = (nick: string, invite = CODE) => ({ nick, invite, adult: true, terms: TERMS });
const code = (i: number) => `ABCDEFGHJKMNPQRS${String(i).padStart(4, "0")}`;
async function member(id = "ala") {
  const db = new Memory([id]);
  db.invite(inviteId(CODE)!);
  const answer = await handle(db, id, "POST", "/join", application(id));
  assert.equal(answer.status, 200);
  return db;
}

test("the text of the terms in the application is the one the server expects", () => {
  const text = readFileSync(new URL("../../apps/desktop/assets/terms.txt", import.meta.url), "utf8");
  assert.ok(text.includes(`(${TERMS})`));
});

test("no table gives anything to clients", () => {
  for (const t of TABLES) assert.ok(!("permissions" in t));
});

test("nicks", () => {
  for (const good of ["ala", "Zażółć_Gęślą", "a.b-c", "12345678901234567890"]) assert.equal(nick(good), good);
  for (const bad of ["ab", "123456789012345678901", "ala ma", "аla", "<b>x</b>", "___", "", null, 5, "ala\n1"]) assert.equal(nick(bad), null);
  assert.equal(nickKey("Żółw"), nickKey("zolw"));
  assert.notEqual(nickKey("ala"), nickKey("ola"));
  assert.equal(suggestNick("Jan Kowalski 🎮"), "Jan_Kowalski_");
  assert.equal(suggestNick("🎮"), "");
});

test("invitations are read with or without hyphens", () => {
  assert.equal(inviteId(CODE), inviteId(" abcdefghjkmnpqrstuvw "));
  assert.equal(inviteId("ABCDE"), null);
  assert.equal(inviteId(undefined), null);
});

test("pictures", () => {
  assert.ok(avatar(jpeg()));
  assert.equal(avatar(jpeg(20_000, 20_000)), null);
  assert.equal(avatar(jpeg(64, 64, [0xff, 0xe1, 0, 4, 1, 2])), null, "Exif");
  assert.equal(avatar(Buffer.from("<svg onload=alert(1)>".repeat(10)).toString("base64")), null);
  assert.equal(avatar("A".repeat(60_000)), null);
  assert.equal(avatar(Buffer.from([0xff, 0xd8, 0xff, 0xc0]).toString("base64")), null);
});

test("nobody without a session, and nothing unknown", async () => {
  const db = new Memory(["ala"]);
  assert.equal((await handle(db, "", "GET", "/me", {})).status, 401);
  assert.equal((await handle(db, "ala", "GET", "/profiles", {})).status, 404);
});

test("joining needs age, terms, a nick and an invitation", async () => {
  const db = new Memory(["ala"]);
  db.invite(inviteId(CODE)!);
  db.invite(inviteId(code(1))!, "2020-01-01T00:00:00.000Z");
  const cases: [object, string][] = [
    [{ adult: false }, "too_young"], [{ adult: "true" }, "too_young"], [{ terms: "stary" }, "terms_changed"], [{ nick: "x" }, "nick_invalid"],
    [{ invite: "" }, "invite_invalid"], [{ invite: code(2) }, "invite_invalid"], [{ invite: code(1) }, "invite_invalid"],
  ];
  for (const [change, error] of cases) {
    assert.equal((await handle(db, "ala", "POST", "/join", { ...application("ala"), ...change })).body.error, error);
  }
  assert.equal((await handle(db, "ala", "GET", "/me", {})).body.state, "new");
  assert.equal((await handle(db, "ala", "POST", "/join", application("ala"))).body.state, "active");
  assert.equal((await handle(db, "ala", "GET", "/me", {})).body.nick, "ala");
  // An answer lost on the way: the second attempt finds the account and uses nothing up.
  assert.equal((await handle(db, "ala", "POST", "/join", application("ala"))).status, 200);
  assert.equal((await db.row("counters", "accounts"))!.count, 1);
});

test("a taken nick leaves the invitation and the seat", async () => {
  const db = await member();
  db.person("ola");
  db.invite(inviteId(code(1))!);
  assert.equal((await handle(db, "ola", "POST", "/join", application("ALA", code(1)))).body.error, "nick_taken");
  assert.equal((await db.row("invites", inviteId(code(1))!))!.uses_left, 1);
  assert.equal((await db.row("counters", "accounts"))!.count, 1);
  assert.equal((await handle(db, "ola", "POST", "/join", application("ola"))).body.error, "invite_used");
});

test("the number of accounts is limited", async () => {
  const db = new Memory(["ala"]);
  db.invite(inviteId(CODE)!);
  await db.update("counters", "accounts", { count: ACCOUNTS });
  assert.equal((await handle(db, "ala", "POST", "/join", application("ala"))).body.error, "full");
  assert.equal((await db.row("invites", inviteId(CODE)!))!.uses_left, 1);
});

test("guessing invitations stops", async () => {
  const db = new Memory(["ala"]);
  const errors = [];
  for (let i = 0; i < 22; i += 1) errors.push((await handle(db, "ala", "POST", "/join", application("ala", code(i)), 1e12)).body.error);
  assert.equal(errors[19], "invite_invalid");
  assert.equal(errors[20], "too_often");
});

test("nick and avatar change; the old picture goes away", async () => {
  const db = await member();
  assert.equal((await handle(db, "ala", "PATCH", "/me", { nick: "Ala2" })).body.nick, "Ala2");
  assert.equal((await handle(db, "ala", "PUT", "/avatar", { image: "nie" })).body.error, "avatar_invalid");
  assert.equal((await handle(db, "ala", "PUT", "/avatar", {})).body.error, "avatar_invalid");
  await handle(db, "ala", "PUT", "/avatar", { image: jpeg() });
  await handle(db, "ala", "PUT", "/avatar", { image: jpeg(32, 32) });
  assert.equal(db.pictures.size, 1);
  assert.equal((await handle(db, "ala", "GET", "/avatar", {})).body.image, jpeg(32, 32));
  assert.equal((await handle(db, "ala", "DELETE", "/avatar", {})).body.avatar, null);
  assert.equal(db.pictures.size, 0);
});

test("the export has everything about the account and no secrets", async () => {
  const db = await member();
  await handle(db, "ala", "PUT", "/avatar", { image: jpeg() });
  const { body } = await handle(db, "ala", "GET", "/export", {});
  const text = JSON.stringify(body);
  for (const part of ["ala@example.com", TERMS, jpeg(), "192.0.2.1"]) assert.ok(text.includes(part), part);
  assert.ok(!text.includes("never"));
});

test("removal frees the nick and the seat, and is finished after a failure", async () => {
  for (const broken of ["", "commit", "removeUser"]) {
    const db = await member();
    await handle(db, "ala", "PUT", "/avatar", { image: jpeg() });
    db.broken = broken;
    const attempt = handle(db, "ala", "DELETE", "/me", {});
    if (broken) await assert.rejects(attempt);
    else assert.equal((await attempt).status, 200);
    if (broken) {
      if (broken === "removeUser") assert.equal((await handle(db, "ala", "GET", "/me", {})).body.error, "deleted");
      assert.equal((await clean(db, false)).deleted, 1);
    }
    assert.equal(db.people.size + db.pictures.size + db.table("profiles").size, 0);
    assert.equal((await db.row("counters", "accounts"))!.count, 0);
    // Only the identifier stays, so that a restored backup does not bring the account back.
    assert.deepEqual(Object.keys((await db.row("deletions", "ala"))!).sort(), ["$id", "created_at", "done"]);
    await clean(db, false, Date.now() + 40 * DAY);
    assert.equal(await db.row("deletions", "ala"), null);
  }
});

test("the hourly job removes what has expired and people who never joined", async () => {
  const db = await member();
  const old = new Date(Date.now() - 2 * DAY).toISOString();
  db.people.get("ala")!.registration = old;
  db.person("dawno", old);
  db.person("teraz");
  db.pictures.set("zgubiony", { bytes: new Uint8Array(), at: old });
  db.executions.set("stare", old).set("nowe", new Date().toISOString());
  for (let i = 0; i < 230; i += 1) db.executions.set(`x${i}`, old);
  db.invite("stare", old);
  await clean(db, false);
  assert.ok(db.people.has("dawno"));
  assert.deepEqual([...db.executions.keys()], ["nowe"]);
  assert.equal(await db.row("invites", "stare"), null);
  await clean(db, true);
  assert.deepEqual([...db.people.keys()].sort(), ["ala", "teraz"]);
  assert.equal(db.pictures.size, 0);
});
