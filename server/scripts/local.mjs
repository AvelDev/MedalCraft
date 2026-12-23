// Appwrite for development on this computer. See docs/server-local.md.
//   node scripts/local.mjs up | stop | check | remove
import { execFileSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const work = join(root, ".local");
const envFile = join(root, ".env.local");
const PROJECT = "medalcraft-appwrite";
const IMAGE = "appwrite/appwrite:2.8.1";
const URL = "http://localhost:8090/v1";
// The executor creates it outside Compose, with a fixed name.
const RUNTIMES = "runtimes";

const run = (args, options = {}) =>
  execFileSync("docker", args, { encoding: "utf8", stdio: ["ignore", "pipe", "inherit"], ...options });
const lines = (args) => run(args).split("\n").map((l) => l.trim()).filter(Boolean);
const compose = (...args) =>
  run(
    ["compose", "-p", PROJECT, "--env-file", envFile, "-f", join(work, "docker-compose.yml"),
      "-f", join(root, "compose.override.yml"), ...args],
    { stdio: args[0] === "config" ? ["ignore", "pipe", "inherit"] : "inherit" },
  );
const secret = () => randomBytes(32).toString("hex");

function fail(text) {
  console.error(text);
  process.exit(1);
}

/** Appwrite's own installer writes the files. It gets neither the network nor the Docker socket. */
function prepare() {
  mkdirSync(work, { recursive: true });
  if (!existsSync(join(work, "docker-compose.yml"))) {
    run(["run", "--rm", "--network", "none", "-e", "DO_NOT_TRACK=1", "-v", `${work}:/usr/src/code/appwrite`,
      "--entrypoint", "install", IMAGE, "--interactive=N", "--no-start=true"]);
  }
  if (existsSync(envFile)) return;
  const usage = secret();
  const connection = `http://appwrite:${usage}@clickhouse:8123/appwrite`;
  const own = {
    DO_NOT_TRACK: "1",
    _APP_OPENSSL_KEY_V1: secret(),
    _APP_EXECUTOR_SECRET: secret(),
    _APP_JOBS_SECRET: secret(),
    _APP_GEO_SECRET: secret(),
    _APP_NOTIFICATIONS_TRACKING_SECRET: secret(),
    _APP_DB_PASS: secret(),
    _APP_DB_ROOT_PASS: secret(),
    _APP_USAGE_PASS: usage,
    _APP_CONNECTIONS_DB_USAGE: connection,
    _APP_CONNECTIONS_DB_EXECUTIONS: connection,
    _APP_WORKER_PER_CORE: "1",
    _APP_FUNCTIONS_RUNTIMES: "node-22",
    _APP_SITES_RUNTIMES: "node-22",
    _APP_EXECUTOR_IMAGES: "openruntimes/node:v5-22",
    // Calls of functions with addresses of people: Appwrite keeps deleted ones twice as long, 20 hours here.
    _APP_MAINTENANCE_RETENTION_EXECUTION: "36000",
    // The sign-in test double listens on this computer; this is host.docker.internal in Docker Desktop.
    _APP_ALLOWED_INTERNAL_ADDRESSES: "192.168.65.254",
    MEDALCRAFT_URL: URL,
    MEDALCRAFT_PROJECT: "medalcraft",
    MEDALCRAFT_CONSOLE_EMAIL: "local@example.com",
    MEDALCRAFT_CONSOLE_PASSWORD: secret(),
  };
  const generated = join(work, ".env");
  const kept = readFileSync(generated, "utf8").split(/\r?\n/).filter((l) => l && !(l.split("=")[0] in own));
  const text = [...kept, ...Object.entries(own).map(([k, v]) => `${k}="${v}"`)].join("\n") + "\n";
  writeFileSync(envFile, text, { mode: 0o600 });
  rmSync(generated);
}

/** Names in this stack are fixed, so another Appwrite or an unlucky neighbour would collide. */
function collisions() {
  const config = JSON.parse(compose("config", "--format", "json"));
  const own = `label=com.docker.compose.project=${PROJECT}`;
  const foreign = (kind, format, extra = []) => {
    const all = lines([kind, "ls", ...extra, "--format", format]);
    const ours = new Set(lines([kind, "ls", ...extra, "--filter", own, "--format", format]));
    return new Set(all.filter((n) => !ours.has(n)));
  };
  const containers = foreign("container", "{{.Names}}", ["-a"]);
  const networks = foreign("network", "{{.Name}}");
  const volumes = foreign("volume", "{{.Name}}");
  const names = Object.values(config.services).map((s) => s.container_name);
  return [
    ...names.filter((n) => containers.has(n)).map((n) => `container ${n}`),
    ...Object.values(config.networks).filter((n) => networks.has(n.name)).map((n) => `network ${n.name}`),
    ...Object.values(config.volumes).filter((v) => volumes.has(v.name)).map((v) => `volume ${v.name}`),
    ...Object.entries(config.services).flatMap(([name, s]) =>
      (s.ports ?? []).filter((p) => p.host_ip !== "127.0.0.1").map((p) => `${name} publishes ${p.published} outside 127.0.0.1`)),
  ];
}

function check() {
  const ids = lines(["ps", "-q", "--filter", `label=com.docker.compose.project=${PROJECT}`]);
  const helpers = functions("-q");
  if (!ids.length) fail("The server is not running.");
  let open = 0;
  for (const c of JSON.parse(run(["inspect", ...new Set([...ids, ...helpers])]))) {
    for (const [port, hosts] of Object.entries(c.NetworkSettings.Ports ?? {})) {
      for (const h of hosts ?? []) {
        console.log(`${c.Name.slice(1)}: ${h.HostIp}:${h.HostPort} -> ${port}`);
        if (h.HostIp !== "127.0.0.1") open += 1;
      }
    }
  }
  if (open) fail(`${open} port(s) can be reached from the network.`);
  console.log("Only 127.0.0.1 is published.");
}

/** Containers in which functions run and are built. Compose does not know them, but their names have the project. */
const functions = (...args) => lines(["ps", ...args, "--filter", "name=^(exc1|job)-medalcraft-"]);

async function healthy() {
  for (let i = 0; i < 150; i += 1) {
    try {
      const r = await fetch(`${URL}/health/version`);
      if (r.ok) return (await r.json()).version;
    } catch {
      // Not listening yet.
    }
    await new Promise((r) => setTimeout(r, 2000));
  }
  return fail("The server did not start within 5 minutes.");
}

const command = process.argv[2];
if (command === "up") {
  prepare();
  const problems = collisions();
  if (problems.length) fail(`Not started:\n${problems.join("\n")}`);
  compose("up", "-d");
  console.log(`Appwrite ${await healthy()} at ${URL}`);
  check();
} else if (command === "stop") {
  compose("stop");
  // Afterwards, so that nothing starts them again.
  const helpers = functions("-aq");
  if (helpers.length) {
    // The executor lets Docker always restart them, so they would come back with Docker, without a server.
    run(["update", "--restart=no", ...helpers]);
    run(["stop", ...helpers]);
  }
} else if (command === "check") {
  check();
} else if (command === "remove") {
  if (process.argv[3] !== "--yes") fail("This deletes the server with all its data. Repeat with --yes.");
  compose("down", "-v");
  const helpers = functions("-aq");
  if (helpers.length) run(["rm", "-f", "-v", ...helpers]);
  // Docker refuses when somebody else uses it.
  if (lines(["network", "ls", "--format", "{{.Name}}"]).includes(RUNTIMES)) run(["network", "rm", RUNTIMES]);
  rmSync(work, { recursive: true, force: true });
  rmSync(envFile, { force: true });
  console.log("Images stay. Their list and the way to delete them: docs/server-local.md.");
} else {
  fail("Usage: node scripts/local.mjs up | stop | check | remove --yes");
}
