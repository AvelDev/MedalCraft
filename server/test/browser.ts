// The browser for tests of the application, together with test/oidc.ts:
//   MEDALCRAFT_TEST_BROWSER=<file> medalcraft   (a build for development writes the address there instead of opening it)
//   node test/browser.ts <file>                 (goes through the sign-in with the test provider instead of Discord)
// More arguments: `deny` refuses, `state` comes back with another state, anything else is the name of the person.
import { existsSync, readFileSync, rmSync } from "node:fs";
import { person, start } from "./oidc.ts";

const [file, how = "Zażółć Gęślą"] = process.argv.slice(2);
if (!file) throw new Error("Usage: node test/browser.ts <file> [deny | state | name] ");
const provider = await start();
try {
  provider.as({ ...person(how), sub: Buffer.from(how).toString("hex"), email: `${Buffer.from(how).toString("hex")}@example.com` });
  provider.refuse(how === "deny");
  while (!existsSync(file) || !readFileSync(file, "utf8")) await new Promise((r) => setTimeout(r, 200));
  let address = readFileSync(file, "utf8").replace("/tokens/oauth2/discord?", "/tokens/oauth2/oidc?");
  rmSync(file);
  const cookies = new Map<string, string>();
  while (!/^http:\/\/127\.0\.0\.1:\d+\/?\?.*state=/.test(address) || address.startsWith("http://127.0.0.1:8091/")) {
    const cookie = [...cookies].map(([k, v]) => `${k}=${v}`).join("; ");
    const r = await fetch(address, { redirect: "manual", headers: { cookie } });
    for (const c of r.headers.getSetCookie()) {
      const pair = c.split(";")[0]!;
      cookies.set(pair.slice(0, pair.indexOf("=")), pair.slice(pair.indexOf("=") + 1));
    }
    const next = r.headers.get("location");
    if (!next) throw new Error(`${r.status} from ${new URL(address).pathname}`);
    address = next;
  }
  if (how === "state") address = address.replace(/state=[^&#]*/, "state=obcy");
  const r = await fetch(address);
  console.log(r.status, (await r.text()).match(/<h2>(.*?)<\/h2>/)?.[1]);
} finally {
  await provider.stop();
}
