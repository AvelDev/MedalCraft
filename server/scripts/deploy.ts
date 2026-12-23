// Applies schema.ts and uploads the functions. Safe to repeat: it adds what is missing and never deletes a column or a table.
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { FUNCTIONS, NO_SERVICES, NO_SIGN_IN, POLICIES, TABLES } from "../schema.ts";
import { AppwriteError, BUCKET, DATABASE } from "../src/appwrite.ts";
import { AVATAR_BYTES } from "../src/rules.ts";
import { need, project, root } from "./env.ts";

const server = project();
const local = need("MEDALCRAFT_URL").startsWith("http://localhost:");
const RUNTIME = "node-22";

/** Create, or change what exists. */
async function put(create: string, id: string, body: Record<string, unknown>, method = "PUT") {
  try {
    await server.call("POST", create, body);
  } catch (e) {
    if (!(e instanceof AppwriteError && e.status === 409)) throw e;
    await server.call(method, `${create}/${id}`, body);
  }
}

for (const method of NO_SIGN_IN) await server.call("PATCH", `/project/auth-methods/${method}`, { enabled: false });
for (const service of NO_SERVICES) await server.call("PATCH", `/project/services/${service}`, { enabled: false });
for (const protocol of ["graphql", "websocket"]) await server.call("PATCH", `/project/protocols/${protocol}`, { enabled: false });
for (const [policy, body] of POLICIES) await server.call("PATCH", `/project/policies/${policy}`, body);
// Lets the browser return to the application on this computer, on any port.
await put("/project/platforms/web", "app", { platformId: "app", name: "MedalCraft", hostname: "localhost" });
if (process.env.MEDALCRAFT_DISCORD_ID && process.env.MEDALCRAFT_DISCORD_SECRET) {
  await server.call("PATCH", "/project/oauth2/discord", {
    clientId: process.env.MEDALCRAFT_DISCORD_ID, clientSecret: process.env.MEDALCRAFT_DISCORD_SECRET, enabled: true,
  });
  console.log("Discord is on.");
} else {
  console.log("Discord is off: MEDALCRAFT_DISCORD_ID and MEDALCRAFT_DISCORD_SECRET are not set.");
}

await put("/tablesdb", DATABASE, { databaseId: DATABASE, name: "MedalCraft" });
for (const { id, columns, indexes } of TABLES) {
  const base = `/tablesdb/${DATABASE}/tables`;
  const body = { tableId: id, name: id, permissions: [], rowSecurity: false };
  type Table = { columns: { key: string }[]; indexes: { key: string }[] };
  const old = await server.call<Table>("GET", `${base}/${id}`).catch((e) => {
    if (e instanceof AppwriteError && e.status === 404) return null;
    throw e;
  });
  if (!old) {
    await server.call("POST", base, {
      ...body, columns: columns.map((c) => ({ required: false, ...c })),
      indexes: indexes.map(({ columns: attributes, ...i }) => ({ ...i, attributes })),
    });
    continue;
  }
  await server.call("PUT", `${base}/${id}`, body);
  for (const { type, ...column } of columns.filter((c) => !old.columns.some((o) => o.key === c.key))) {
    await server.call("POST", `${base}/${id}/columns/${type}`, { required: false, ...column });
  }
  for (const index of indexes.filter((i) => !old.indexes.some((o) => o.key === i.key))) {
    await server.call("POST", `${base}/${id}/indexes`, index);
  }
}
await server.create("counters", "accounts", { count: 0 }).catch((e) => {
  if (!(e instanceof AppwriteError && e.status === 409)) throw e;
});
await put("/storage/buckets", BUCKET, {
  bucketId: BUCKET, name: BUCKET, permissions: [], fileSecurity: false, maximumFileSize: AVATAR_BYTES,
  allowedFileExtensions: ["jpg"], transformations: false, stripMetadata: true,
});

const folder = mkdtempSync(join(tmpdir(), "medalcraft-server-"));
try {
  for (const f of readdirSync(join(root, "build"))) copyFileSync(join(root, "build", f), join(folder, f));
  writeFileSync(join(folder, "package.json"), JSON.stringify({ type: "module" }));
  execFileSync("tar", ["-czf", "code.tar.gz", "package.json", ...readdirSync(folder).filter((f) => f.endsWith(".js"))], { cwd: folder });
  const code = readFileSync(join(folder, "code.tar.gz"));
  for (const f of FUNCTIONS) {
    // No logs of what people do.
    await put("/functions", f.functionId, { ...f, runtime: RUNTIME, logging: f.functionId === "jobs", commands: "", deploymentRetention: 7 });
    if (local) {
      const variable = { variableId: `${f.functionId}-endpoint`, key: "MEDALCRAFT_ENDPOINT", value: "http://host.docker.internal:8090/v1", secret: false };
      await put(`/functions/${f.functionId}/variables`, variable.variableId, variable);
    }
    const form = new FormData();
    form.set("activate", "true");
    form.set("code", new Blob([code]), "code.tar.gz");
    const { $id } = await server.call<{ $id: string }>("POST", `/functions/${f.functionId}/deployments`, form);
    for (;;) {
      const path = `/functions/${f.functionId}/deployments/${$id}`;
      const d = await server.call<{ status: string; buildLogs: string }>("GET", path);
      if (d.status === "ready") break;
      if (d.status === "failed" || d.status === "canceled") throw new Error(`${f.functionId}: ${d.status}\n${d.buildLogs}`);
      await new Promise((r) => setTimeout(r, 1000));
    }
    console.log(`Function ${f.functionId} is ready.`);
  }
} finally {
  rmSync(folder, { recursive: true, force: true });
}
