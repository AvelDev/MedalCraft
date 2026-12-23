// Everything the server keeps, and who may touch it. scripts/deploy.ts applies it.
import { ACCOUNTS } from "./src/rules.ts";

type Column =
  | { key: string; type: "varchar"; size: number; required?: boolean }
  | { key: string; type: "integer"; min: number; required: boolean }
  | { key: string; type: "boolean" | "datetime"; required: boolean };
type Index = { key: string; type: "key" | "unique"; columns: string[] };
type Table = { id: string; columns: Column[]; indexes: Index[] };

/** No table has permissions: a client reaches them only through the function `api`. */
export const TABLES: Table[] = [
  {
    // Identifier: account
    id: "profiles",
    columns: [
      { key: "nick", type: "varchar", size: 20, required: true },
      { key: "nick_key", type: "varchar", size: 40, required: true },
      { key: "avatar", type: "varchar", size: 36 },
      { key: "terms", type: "varchar", size: 32, required: true },
      { key: "created_at", type: "datetime", required: true },
    ],
    indexes: [
      { key: "nick_key", type: "unique", columns: ["nick_key"] },
      { key: "avatar", type: "key", columns: ["avatar"] },
    ],
  },
  {
    // Identifier: hash of the code
    id: "invites",
    columns: [
      { key: "uses_left", type: "integer", min: 0, required: true },
      { key: "expires_at", type: "datetime", required: true },
    ],
    indexes: [{ key: "expires_at", type: "key", columns: ["expires_at"] }],
  },
  {
    // Identifier: "accounts" for their number, otherwise a hash of who, what and when
    id: "counters",
    columns: [
      { key: "count", type: "integer", min: 0, required: true },
      { key: "expires_at", type: "datetime", required: false },
    ],
    indexes: [{ key: "expires_at", type: "key", columns: ["expires_at"] }],
  },
  {
    // Identifier: hash of both accounts. One row for two people, so whatever they do at the same time meets here.
    id: "relations",
    columns: [
      // In alphabetical order
      { key: "one_id", type: "varchar", size: 36, required: true },
      { key: "two_id", type: "varchar", size: 36, required: true },
      // friends | one: invited by the first | two: invited by the second | none: only a block
      { key: "link", type: "varchar", size: 8, required: true },
      { key: "one_blocks", type: "boolean", required: true },
      { key: "two_blocks", type: "boolean", required: true },
      // The nick of the other person when it was invited or blocked. A later one is only for friends.
      { key: "one_label", type: "varchar", size: 20 },
      { key: "two_label", type: "varchar", size: 20 },
      // Grows with each change; a change based on an old row fails.
      { key: "version", type: "integer", min: 0, required: true },
      { key: "changed_at", type: "datetime", required: true },
    ],
    indexes: [
      { key: "one", type: "key", columns: ["one_id"] },
      { key: "two", type: "key", columns: ["two_id"] },
    ],
  },
  {
    // Identifier: account. Exists only while the person shares it.
    id: "status",
    columns: [
      { key: "game", type: "varchar", size: 64 },
      { key: "expires_at", type: "datetime", required: true },
    ],
    indexes: [{ key: "expires_at", type: "key", columns: ["expires_at"] }],
  },
  {
    // Identifier: account
    id: "deletions",
    columns: [
      { key: "done", type: "boolean", required: true },
      { key: "created_at", type: "datetime", required: true },
    ],
    indexes: [{ key: "done", type: "key", columns: ["done", "created_at"] }],
  },
];

export const FUNCTIONS = [
  {
    functionId: "api",
    name: "api",
    entrypoint: "api.js",
    execute: ["users"],
    schedule: "",
    timeout: 25,
    scopes: ["rows.read", "rows.write", "files.read", "files.write", "users.read", "users.write", "sessions.read"],
  },
  {
    functionId: "jobs",
    name: "jobs",
    entrypoint: "jobs.js",
    execute: [],
    schedule: "7 * * * *",
    timeout: 300,
    scopes: ["rows.read", "rows.write", "files.read", "files.write", "users.read", "users.write", "executions.read", "executions.write"],
  },
];

/** Ways to an account other than the browser with Discord. */
export const NO_SIGN_IN = ["email-password", "magic-url", "email-otp", "anonymous", "invites", "jwt", "phone", "passkey"];

/** Closed for clients; keys of functions still work. A second lock besides the permissions. */
export const NO_SERVICES = [
  "avatars", "databases", "graphql", "health", "locale", "messaging", "migrations", "project", "proxy", "sites", "storage",
  "tablesdb", "teams", "users", "vcs",
];

export const POLICIES: [path: string, body: Record<string, unknown>][] = [
  // Also people who signed in and have not joined yet; `jobs` removes them after a day.
  ["user-limit", { total: ACCOUNTS * 3 }],
  ["session-duration", { duration: 90 * 24 * 3600 }],
  ["session-limit", { total: 10 }],
];
