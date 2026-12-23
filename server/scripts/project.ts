// Creates the owner of the local console, the project and its key. Only for the server on this computer:
// on Appwrite Cloud the owner does it in the console.
import { Appwrite, AppwriteError } from "../src/appwrite.ts";
import { need, remember } from "./env.ts";

const SCOPES = [
  "project.read", "project.write", "platforms.read", "platforms.write", "policies.read", "policies.write", "project.oauth2.read", "project.oauth2.write",
  "databases.read", "databases.write", "tables.read", "tables.write", "columns.read", "columns.write", "indexes.read", "indexes.write",
  "rows.read", "rows.write", "buckets.read", "buckets.write", "files.read", "files.write", "functions.read", "functions.write",
  "executions.read", "executions.write", "users.read", "users.write", "sessions.read", "sessions.write",
];

const url = need("MEDALCRAFT_URL");
if (!url.startsWith("http://localhost:")) throw new Error("Only for the local server.");
const id = need("MEDALCRAFT_PROJECT");
const email = need("MEDALCRAFT_CONSOLE_EMAIL");
const password = need("MEDALCRAFT_CONSOLE_PASSWORD");

let cookie = "";
async function ask<T = { $id: string }>(method: string, path: string, body?: unknown, project = "console"): Promise<T> {
  const r = await fetch(url + path, {
    method,
    headers: {
      "content-type": "application/json", "x-appwrite-project": project, cookie,
      ...(project !== "console" && { "x-appwrite-mode": "admin" }),
    },
    ...(body !== undefined && { body: JSON.stringify(body) }),
  });
  const text = await r.text();
  const value = text ? JSON.parse(text) : {};
  if (!r.ok) throw new AppwriteError(r.status, value.type, value.message);
  const set = r.headers.getSetCookie().map((c) => c.split(";")[0]!);
  if (set.length) cookie = set.join("; ");
  return value as T;
}
const exists = (e: unknown) => {
  if (!(e instanceof AppwriteError && e.status === 409)) throw e;
};

if (process.env.MEDALCRAFT_KEY && (await new Appwrite(url, id, process.env.MEDALCRAFT_KEY).call("GET", "/users").catch(() => null))) {
  console.log("The project is ready.");
  process.exit(0);
}
const signIn = () => ask("POST", "/account/sessions/email", { email, password });
await signIn().catch(async (e) => {
  if (!(e instanceof AppwriteError && e.status === 401)) throw e;
  await ask("POST", "/account", { userId: "owner", email, password, name: "Local" });
  await signIn();
});
const teams = await ask<{ teams: { $id: string }[] }>("GET", "/teams");
const team = teams.teams[0]?.$id ?? (await ask("POST", "/teams", { teamId: "local", name: "Local" })).$id;
await ask("POST", "/projects", { projectId: id, name: "MedalCraft", teamId: team, region: "default" }).catch(exists);
const key = await ask<{ secret: string }>("POST", "/project/keys", { keyId: "unique()", name: "deploy", scopes: SCOPES }, id);
remember("MEDALCRAFT_KEY", key.secret);
console.log(`Project ${id} is ready.`);
