// A sign-in provider for tests on this computer: it lets everybody in as the person chosen last. Never deployed.
// On its own: node test/oidc.ts — then the application can be tried without Discord.
import { randomBytes } from "node:crypto";
import { createServer } from "node:http";
import { project } from "../scripts/env.ts";

export type Person = { sub: string; name: string; email: string; email_verified: boolean };
const PORT = 8091;

export const person = (name: string): Person => {
  const sub = randomBytes(8).toString("hex");
  return { sub, name, email: `${sub}@example.com`, email_verified: true };
};

export async function start() {
  const codes = new Map<string, Person>();
  let current = person("Zażółć Gęślą");
  let refuse = false;
  const secret = randomBytes(16).toString("hex");
  const server = createServer(async (req, res) => {
    const url = new URL(req.url ?? "/", `http://127.0.0.1:${PORT}`);
    let body = "";
    for await (const part of req) body += part;
    const json = (status: number, value: unknown) => {
      res.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify(value));
    };
    if (url.pathname === "/authorize") {
      const back = new URL(url.searchParams.get("redirect_uri")!);
      back.searchParams.set("state", url.searchParams.get("state") ?? "");
      if (refuse) {
        back.searchParams.set("error", "access_denied");
      } else {
        const code = randomBytes(16).toString("hex");
        codes.set(code, current);
        back.searchParams.set("code", code);
      }
      res.writeHead(302, { location: back.href }).end();
    } else if (url.pathname === "/token") {
      const form = new URLSearchParams(body);
      const who = codes.get(form.get("code") ?? "");
      codes.delete(form.get("code") ?? "");
      if (!who || form.get("client_secret") !== secret) return json(400, { error: "invalid_grant" });
      json(200, { access_token: Buffer.from(JSON.stringify(who)).toString("base64url"), token_type: "Bearer", expires_in: 3600 });
    } else if (url.pathname === "/userinfo") {
      const token = (req.headers.authorization ?? "").replace("Bearer ", "");
      json(200, JSON.parse(Buffer.from(token, "base64url").toString()));
    } else if (url.pathname === "/next" && req.method === "POST") {
      const wanted = JSON.parse(body) as Partial<Person>;
      current = { ...person(wanted.name ?? "Test"), ...wanted };
      json(200, current);
    } else {
      json(404, {});
    }
  });
  await new Promise<void>((done) => server.listen(PORT, "127.0.0.1", done));
  const appwrite = project();
  await appwrite.call("PATCH", "/project/oauth2/oidc", {
    clientId: "medalcraft-test", clientSecret: secret, enabled: true,
    authorizationURL: `http://127.0.0.1:${PORT}/authorize`,
    tokenURL: `http://host.docker.internal:${PORT}/token`,
    userInfoURL: `http://host.docker.internal:${PORT}/userinfo`,
  });
  return {
    as: (who: Person) => { current = who; },
    refuse: (value: boolean) => { refuse = value; },
    async stop() {
      await appwrite.call("PATCH", "/project/oauth2/oidc", { enabled: false });
      server.closeAllConnections();
      await new Promise((done) => server.close(done));
    },
  };
}

if (import.meta.main) {
  const provider = await start();
  console.log(`Test provider at http://127.0.0.1:${PORT}. Start the application with MEDALCRAFT_TEST_SIGN_IN=oidc.`);
  process.on("SIGINT", () => void provider.stop());
}
