import assert from "node:assert/strict";
import { test } from "node:test";
import { clean, handle } from "../src/accounts.ts";
import { FRIENDS, game, nickKey, RECEIVED, SENT } from "../src/rules.ts";
import { Memory } from "./memory.ts";

const MINUTE = 60_000;
const NOW = Date.parse("2026-12-23T12:00:00Z");

function town(...people: string[]) {
  const db = new Memory(people);
  for (const id of people) db.table("profiles").set(id, { $id: id, nick: id, nick_key: nickKey(id), terms: "x", created_at: "x" });
  db.table("counters").get("accounts")!.count = people.length;
  const ask = async (who: string, method: string, path: string, body = {}, now = NOW) => handle(db, who, method, path, body, now);
  const people_ = async (who: string, now = NOW) => (await ask(who, "GET", "/friends", {}, now)).body.people as any[];
  return {
    db, ask, people: people_,
    see: async (who: string) => Object.fromEntries((await people_(who)).map((p) => [p.nick, p.state])),
    invite: (who: string, nick: string) => ask(who, "POST", "/friends", { nick }),
    /** With the identifier from the list of that person, or a given one. */
    do: async (who: string, action: string, nick: string, id?: string) =>
      ask(who, "PATCH", "/friends", { action, id: id ?? (await people_(who)).find((p) => p.nick === nick)?.id }),
  };
}

test("an invitation is answered, taken back, and a friend removed", async () => {
  const t = town("ala", "ola");
  assert.equal((await t.invite("ala", "OLA")).body.person && (await t.see("ala")).ola, "sent");
  assert.deepEqual(await t.see("ola"), { ala: "received" });
  assert.equal((await t.invite("ala", "ola")).body.error, "already_sent");
  assert.equal((await t.do("ola", "decline", "ala")).status, 200);
  assert.equal(t.db.table("relations").size, 0);
  await t.invite("ala", "ola");
  assert.equal((await t.do("ala", "cancel", "ola")).status, 200);
  assert.deepEqual(await t.see("ola"), {});
  await t.invite("ala", "ola");
  assert.deepEqual(((await t.do("ola", "accept", "ala")).body.person as any).state, "friend");
  assert.deepEqual([await t.see("ala"), await t.see("ola")], [{ ola: "friend" }, { ala: "friend" }]);
  assert.equal((await t.invite("ola", "ala")).body.error, "already_friends");
  await t.do("ala", "remove", "ola");
  assert.deepEqual([await t.see("ala"), await t.see("ola")], [{}, {}]);
});

test("people are found only by the whole nick", async () => {
  const t = town("ala", "ola");
  for (const [nick, error] of [["ol", "nick_invalid"], ["ol*", "nick_invalid"], ["olaf", "no_person"], ["ala", "yourself"], ["%%%", "nick_invalid"]]) {
    assert.equal((await t.invite("ala", nick!)).body.error, error);
  }
  let last;
  for (let i = 0; i < 31; i += 1) last = await t.invite("ala", `nikt${i}`);
  assert.equal(last!.body.error, "too_often");
});

test("two people who invite each other become friends", async () => {
  const t = town("ala", "ola");
  await Promise.all([t.invite("ala", "ola"), t.invite("ola", "ala")]);
  assert.deepEqual([await t.see("ala"), await t.see("ola")], [{ ola: "friend" }, { ala: "friend" }]);
  assert.equal(t.db.table("relations").size, 1);
});

test("only the two may touch a relation, and each only its own side", async () => {
  const t = town("ala", "ola", "ewa");
  await t.invite("ala", "ola");
  const [{ id }] = await t.people("ala") as [any];
  for (const action of ["accept", "decline", "cancel", "remove", "block", "unblock"]) {
    assert.equal((await t.do("ewa", action, "", id)).status, 404, action);
  }
  for (const action of ["accept", "decline", "remove", "unblock"]) assert.equal((await t.do("ala", action, "", id)).status, 404, action);
  for (const action of ["cancel", "remove", "unblock"]) assert.equal((await t.do("ola", action, "", id)).status, 404, action);
  assert.equal((await t.do("ala", "steal", "", id)).status, 400);
  assert.equal((await t.do("ala", "cancel", "", "../../profiles/rows")).status, 400);
  assert.deepEqual(await t.see("ola"), { ala: "received" });
  assert.deepEqual(await t.people("ewa"), []);
  t.db.person("nowa");
  for (const [method, path, body] of [["GET", "/friends", {}], ["POST", "/friends", { nick: "ola" }], ["PUT", "/status", { game: null }]] as const) {
    assert.equal((await t.ask("nowa", method, path, body)).body.error, "no_profile", path);
    assert.equal((await t.ask("", method, path, body)).status, 401);
  }
});

test("a blocked person cannot tell a block from no answer", async () => {
  const t = town("ala", "ola", "ewa");
  // Friends: for the blocked one it looks like an ended friendship.
  for (const other of ["ola", "ewa"]) {
    await t.invite("ala", other);
    await t.do(other, "accept", "ala");
  }
  const ids = Object.fromEntries((await t.people("ala")).map((p) => [p.nick, p.id]));
  await t.ask("ola", "PUT", "/status", { game: "Tajna gra" });
  await t.do("ola", "block", "ala");
  await t.do("ewa", "remove", "ala");
  assert.deepEqual(await t.people("ala"), []);
  assert.deepEqual(await t.see("ola"), { ala: "blocked" });
  for (const action of ["remove", "accept", "block", "unblock", "cancel"]) {
    assert.deepEqual(await t.do("ala", action, "", ids.ola), await t.do("ala", action, "", ids.ewa), action);
  }
  // A new invitation is taken in the same way and waits without an answer.
  const [blocked, plain] = [await t.invite("ala", "ola"), await t.invite("ala", "ewa")];
  const plainly = (a: any) => ({ ...a.body.person, id: 0, nick: 0 });
  assert.deepEqual([blocked.status, plainly(blocked)], [plain.status, plainly(plain)]);
  assert.deepEqual(await t.see("ala"), { ola: "sent", ewa: "sent" });
  assert.deepEqual(await t.see("ola"), { ala: "blocked" });
  assert.equal((await t.do("ola", "accept", "ala")).status, 404);
  // Also a later nick stays unknown, for both.
  await t.ask("ola", "PATCH", "/me", { nick: "Ukryta" });
  await t.ask("ala", "PATCH", "/me", { nick: "Nowa" });
  assert.deepEqual(await t.see("ala"), { ola: "sent", ewa: "sent" });
  assert.deepEqual(await t.see("ola"), { ala: "blocked" });
  const file = JSON.stringify((await t.ask("ala", "GET", "/export")).body);
  assert.ok(!/block|Ukryta|Tajna/.test(file));
  assert.equal((await t.invite("ola", "nowa")).body.error, "blocked_by_you");
  // The end of the block shows what has waited.
  await t.do("ola", "unblock", "ala");
  assert.deepEqual(await t.see("ola"), { Nowa: "received" });
});

test("a block ends the invitation of the blocker and hides that of the other", async () => {
  const t = town("ala", "ola");
  await t.invite("ala", "ola");
  await t.do("ola", "block", "ala");
  assert.deepEqual([await t.see("ala"), await t.see("ola")], [{ ola: "sent" }, { ala: "blocked" }]);
  await t.do("ala", "block", "ola");
  assert.deepEqual([await t.see("ala"), await t.see("ola")], [{ ola: "blocked" }, { ala: "blocked" }]);
  await t.do("ola", "unblock", "ala");
  assert.deepEqual([await t.see("ala"), await t.see("ola")], [{ ola: "blocked" }, {}]);
  await t.do("ala", "unblock", "ola");
  assert.equal(t.db.table("relations").size, 0);
});

test("whatever happens at the same time, a block holds", async () => {
  for (let i = 0; i < 20; i += 1) {
    const t = town("ala", "ola");
    await t.invite("ala", "ola");
    const [{ id }] = await t.people("ola") as [any];
    await Promise.all([t.do("ola", "accept", "", id), t.do("ola", "block", "", id), t.do("ala", "cancel", "", id), t.invite("ala", "ola")]);
    const row = [...t.db.table("relations").values()][0];
    if (row?.one_blocks || row?.two_blocks) assert.notEqual(row.link, "friends");
  }
});

test("friends and invitations have limits", async () => {
  const crowd = Array.from({ length: 60 }, (_, i) => `osoba${i}`);
  const t = town("ala", "ola", ...crowd);
  const row = (a: string, b: string, link: string) => {
    const [one_id, two_id] = a < b ? [a, b] : [b, a];
    const side = link === "friends" ? link : link === one_id ? "one" : "two";
    t.db.table("relations").set(`${a}${b}`, { $id: `${a}${b}`, one_id, two_id, link: side, one_blocks: false, two_blocks: false, one_label: b, two_label: b, version: 0 });
  };
  for (const c of crowd.slice(0, SENT)) row("ala", c, "ala");
  assert.equal((await t.invite("ala", "ola")).body.error, "sent_full");
  t.db.table("relations").clear();
  for (const c of crowd.slice(0, RECEIVED)) row("ola", c, c);
  assert.equal((await t.invite("ala", "ola")).body.error, "their_inbox_full");
  t.db.table("relations").clear();
  await t.invite("ala", "ola");
  for (const c of crowd.slice(0, FRIENDS)) row("ola", c, "friends");
  assert.equal((await t.do("ola", "accept", "ala")).body.error, "friends_full");
  await t.do("ala", "cancel", "ola");
  await t.invite("ola", "ala");
  assert.equal((await t.do("ala", "accept", "ola")).body.error, "their_friends_full");
});

test("names of games are short and plain", () => {
  assert.equal(game("  Wiedźmin\n\t3 \u202e"), "Wiedźmin 3");
  assert.equal([...game("🎮".repeat(100))!].length, 64);
  assert.equal(game(null), null);
  assert.equal(game(" \0 "), null);
  for (const bad of [undefined, 5, {}, ["a"]]) assert.equal(game(bad), undefined);
});

test("friends see the status until it expires or is switched off", async () => {
  const t = town("ala", "ola", "ewa");
  await t.invite("ala", "ola");
  await t.invite("ewa", "ola");
  await t.do("ola", "accept", "ala");
  const seen = async (now: number) => (({ online, game }) => ({ online, game }))((await t.people("ala", now))[0]);
  assert.deepEqual(await seen(NOW), { online: false, game: null });
  assert.equal((await t.ask("ola", "PUT", "/status", { game: "Gra" })).status, 200);
  assert.deepEqual(await seen(NOW), { online: true, game: "Gra" });
  assert.deepEqual(await seen(NOW + 14 * MINUTE), { online: true, game: "Gra" });
  assert.deepEqual(await seen(NOW + 15 * MINUTE), { online: false, game: null });
  // An invitation gives nobody a status.
  assert.ok(!("online" in (await t.people("ola")).find((p) => p.nick === "ewa")));
  assert.ok(!("online" in (await t.people("ewa"))[0]));
  assert.equal((await t.ask("ola", "PUT", "/status", { game: null }, NOW + 1000)).body.error, "too_often");
  assert.equal((await t.ask("ola", "PUT", "/status", { game: null }, NOW + MINUTE)).status, 200);
  assert.deepEqual(await seen(NOW + MINUTE), { online: true, game: null });
  await t.ask("ola", "DELETE", "/status");
  assert.equal(t.db.table("status").size, 0);
  await t.ask("ola", "PUT", "/status", { game: "Gra" });
  await clean(t.db, false, NOW + 16 * MINUTE);
  assert.equal(t.db.table("status").size, 0);
});

test("the export has relations and the status; removal takes them away", async () => {
  const t = town("ala", "ola", "ewa");
  await t.invite("ala", "ola");
  await t.do("ola", "accept", "ala");
  await t.invite("ewa", "ala");
  await t.do("ala", "block", "ewa");
  await t.ask("ala", "PUT", "/status", { game: "Gra" });
  const { body } = await t.ask("ala", "GET", "/export");
  assert.deepEqual((body.relations as any[]).map((r) => [r.nick, r.state]), [["ola", "friend"], ["ewa", "blocked"]]);
  assert.equal((body.status as any).game, "Gra");
  assert.equal((await t.ask("ala", "DELETE", "/me")).status, 200);
  assert.equal(t.db.table("relations").size + t.db.table("status").size, 0);
  assert.deepEqual([await t.people("ola"), await t.people("ewa")], [[], []]);
  // A request that was running during the removal.
  await t.db.create("relations", "x", { one_id: "ala", two_id: "ola", link: "one" });
  await clean(t.db, true, NOW + 60 * MINUTE);
  assert.equal(t.db.table("relations").size, 0);
});
