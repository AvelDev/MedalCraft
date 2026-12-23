// The server in memory, with the promises that matter: unique nicks, bounds and all-or-nothing changes.
import { AppwriteError, type Backend, type Filter, type Operation, type Row, type User } from "../src/appwrite.ts";

const fail = (status: number, type: string): never => {
  throw new AppwriteError(status, type, "");
};

export class Memory implements Backend {
  tables = new Map<string, Map<string, Row>>();
  people = new Map<string, User>();
  pictures = new Map<string, { bytes: Uint8Array; at: string }>();
  executions = new Map<string, string>();
  /** Fails the next call with this name. */
  broken = "";

  constructor(people: string[] = []) {
    this.table("counters").set("accounts", { $id: "accounts", count: 0 });
    for (const id of people) this.person(id);
  }

  table(name: string) {
    if (!this.tables.has(name)) this.tables.set(name, new Map());
    return this.tables.get(name)!;
  }
  person(id: string, registration = new Date().toISOString()) {
    this.people.set(id, { $id: id, name: `Imię ${id}`, email: `${id}@example.com`, registration });
  }
  invite(id: string, expires = "2999-01-01T00:00:00.000Z") {
    this.table("invites").set(id, { $id: id, uses_left: 1, expires_at: expires });
  }
  #trip(name: string) {
    if (this.broken !== name) return;
    this.broken = "";
    fail(500, "broken");
  }
  #unique(table: string, id: string, data: Record<string, unknown>) {
    if (table !== "profiles" || !data.nick_key) return;
    for (const r of this.table(table).values()) if (r.$id !== id && r.nick_key === data.nick_key) fail(409, "row_already_exists");
  }
  #apply(o: Operation) {
    const table = this.table(o.table);
    const row = table.get(o.row);
    const data = o.data ?? {};
    if (o.action === "create") {
      if (row) fail(409, "row_already_exists");
      this.#unique(o.table, o.row, data);
      table.set(o.row, { $id: o.row, ...data });
      return;
    }
    if (!row) return fail(404, "row_not_found");
    if (o.action === "delete") {
      table.delete(o.row);
    } else if (o.action === "update") {
      this.#unique(o.table, o.row, data);
      table.set(o.row, { ...row, ...data });
    } else {
      const field = String(data.column);
      const value = Number(row[field]) + (o.action === "increment" ? 1 : -1);
      if (value > Number(data.max ?? Infinity) || value < Number(data.min ?? -Infinity)) fail(400, "row_limit_exceeded");
      table.set(o.row, { ...row, [field]: value });
    }
  }

  async row(table: string, id: string) {
    return this.table(table).get(id) ?? null;
  }
  async find(table: string, { equal, either, before, after }: Filter, last: string | null = null) {
    const all = [...this.table(table).values()];
    return all.slice(last ? all.findIndex((r) => r.$id === last) + 1 : 0)
      .filter((r) => !equal || [equal[1]].flat().includes(r[equal[0]]))
      .filter((r) => !either || either[0].some((f) => r[f] === either[1]))
      .filter((r) => !before || (r[before[0]] != null && String(r[before[0]]) < before[1]))
      .filter((r) => !after || (r[after[0]] != null && String(r[after[0]]) > after[1]))
      .slice(0, 100);
  }
  async create(table: string, row: string, data: Record<string, unknown>) {
    this.#apply({ action: "create", table, row, data });
  }
  async update(table: string, row: string, data: Record<string, unknown>) {
    this.#apply({ action: "update", table, row, data });
  }
  async remove(table: string, id: string) {
    this.table(table).delete(id);
  }
  async increment(table: string, row: string, column: string, max: number) {
    this.#apply({ action: "increment", table, row, data: { column, max } });
  }
  async commit(operations: Operation[]) {
    this.#trip("commit");
    const saved = new Map([...this.tables].map(([name, rows]) => [name, new Map(rows)]));
    try {
      for (const o of operations) this.#apply(o);
    } catch (e) {
      this.tables = saved;
      throw e;
    }
  }
  async user(id: string) {
    return this.people.get(id) ?? null;
  }
  async users(after: string | null) {
    const all = [...this.people.values()];
    const from = after ? all.findIndex((u) => u.$id === after) + 1 : 0;
    return all.slice(from, from + 100);
  }
  async removeUser(id: string) {
    this.#trip("removeUser");
    this.people.delete(id);
  }
  async sessions() {
    return [{ $createdAt: "x", ip: "192.0.2.1", provider: "discord", providerUid: "1", secret: "never" }];
  }
  async saveFile(id: string, bytes: Uint8Array) {
    this.pictures.set(id, { bytes, at: new Date().toISOString() });
  }
  async file(id: string) {
    return this.pictures.get(id)?.bytes ?? null;
  }
  async files() {
    return [...this.pictures].map(([$id, f]) => ({ $id, $createdAt: f.at }));
  }
  async removeFile(id: string) {
    this.pictures.delete(id);
  }
  async calls(time: string) {
    return [...this.executions].filter(([, at]) => at < time).slice(0, 100).map(([$id]) => ({ $id }));
  }
  async removeCall(id: string) {
    this.executions.delete(id);
  }
}

/** The smallest picture that passes the check: headers only, no viewer would show it. */
export function jpeg(width = 64, height = 64, extra: number[] = []): string {
  const size = [height >> 8, height & 255, width >> 8, width & 255];
  const bytes = [0xff, 0xd8, ...extra, 0xff, 0xc0, 0, 11, 8, ...size, 1, 1, 0x11, 0, 0xff, 0xda, 0, 8, 1, 1, 0, 0, 63, 0];
  return Buffer.from([...bytes, ...new Array(100).fill(0), 0xff, 0xd9]).toString("base64");
}
