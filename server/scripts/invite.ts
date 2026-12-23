// Prints new invitations; the server keeps only their hashes. npm run invite -- [how many] [days]
import { randomInt } from "node:crypto";
import { inviteId } from "../src/rules.ts";
import { project } from "./env.ts";

// Without 0, O, 1, I and L, which are easy to confuse.
const LETTERS = "ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const count = Number(process.argv[2] ?? 1);
const days = Number(process.argv[3] ?? 14);
if (!(count >= 1 && count <= 150) || !(days >= 1 && days <= 90)) throw new Error("1–150 invitations, 1–90 days");
const server = project();
for (let i = 0; i < count; i += 1) {
  const code = Array.from({ length: 20 }, () => LETTERS[randomInt(LETTERS.length)]).join("");
  const expires = new Date(Date.now() + days * 86_400_000).toISOString();
  await server.create("invites", inviteId(code)!, { uses_left: 1, expires_at: expires });
  console.log(code.match(/.{5}/g)!.join("-"));
}
