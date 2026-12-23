// The few calls of the Appwrite REST API that the server needs. No SDK: nothing to install in a function.

export class AppwriteError extends Error {
  readonly status: number;
  readonly type: string;
  constructor(status: number, type: string, message: string) {
    super(`${status} ${type}: ${message}`);
    this.status = status;
    this.type = type;
  }
}

export const DATABASE = "main";
export const BUCKET = "images";

export type Row = { $id: string; [field: string]: unknown };
export type Operation = {
  action: "create" | "update" | "delete" | "increment" | "decrement";
  table: string;
  row: string;
  data?: Record<string, unknown>;
};
export type User = { $id: string; name: string; email: string; registration: string };

export type StoredFile = { $id: string; $createdAt: string };
export type Filter = {
  /** One value or any of a list (100 at most). `$id` works too. */
  equal?: [field: string, value: unknown];
  /** The value in any of these fields. */
  either?: [fields: string[], value: unknown];
  before?: [field: string, value: string];
  after?: [field: string, value: string];
};

/** What the rules of the community need. Tests have one in memory. */
export interface Backend {
  row(table: string, id: string): Promise<Row | null>;
  /** 100 rows at most, those that follow the row `last`. */
  find(table: string, filter: Filter, last?: string | null): Promise<Row[]>;
  create(table: string, id: string, data: Record<string, unknown>): Promise<void>;
  update(table: string, id: string, data: Record<string, unknown>): Promise<void>;
  remove(table: string, id: string): Promise<void>;
  /** Throws an AppwriteError with status 400 when the value would pass `max`. */
  increment(table: string, id: string, field: string, max: number): Promise<void>;
  /** All of them or none. */
  commit(operations: Operation[]): Promise<void>;
  user(id: string): Promise<User | null>;
  users(after: string | null): Promise<User[]>;
  removeUser(id: string): Promise<void>;
  sessions(user: string): Promise<Record<string, unknown>[]>;
  saveFile(id: string, bytes: Uint8Array): Promise<void>;
  file(id: string): Promise<Uint8Array | null>;
  files(after: string | null): Promise<StoredFile[]>;
  removeFile(id: string): Promise<void>;
  /** Appwrite keeps who called the function `api`, when and from which address. The oldest 100 before `time`. */
  calls(time: string): Promise<{ $id: string }[]>;
  removeCall(id: string): Promise<void>;
}

const query = (method: string, attribute?: string, values?: unknown[]) =>
  JSON.stringify({ method, ...(attribute && { attribute }), ...(values && { values }) });
const search = (queries: string[]) => queries.map((q) => `queries[]=${encodeURIComponent(q)}`).join("&");
const page = (after: string | null) =>
  search([query("limit", undefined, [100]), ...(after ? [query("cursorAfter", undefined, [after])] : [])]);

/** Missing things are a normal answer. */
async function orNull<T>(answer: Promise<T>): Promise<T | null> {
  try {
    return await answer;
  } catch (e) {
    if (e instanceof AppwriteError && e.status === 404) return null;
    throw e;
  }
}

export class Appwrite implements Backend {
  readonly #url: string;
  readonly #headers: Record<string, string>;

  constructor(url: string, project: string, key: string) {
    this.#url = url;
    this.#headers = { "x-appwrite-project": project, "x-appwrite-key": key };
  }

  async send(method: string, path: string, body?: unknown): Promise<Response> {
    const form = body instanceof FormData;
    const response = await fetch(this.#url + path, {
      method,
      headers: form || body === undefined ? this.#headers : { ...this.#headers, "content-type": "application/json" },
      ...(body !== undefined && { body: form ? body : JSON.stringify(body) }),
      signal: AbortSignal.timeout(30_000),
    });
    if (!response.ok) {
      const e = (await response.json().catch(() => ({}))) as { type?: string; message?: string };
      throw new AppwriteError(response.status, e.type ?? "unknown", e.message ?? "");
    }
    return response;
  }

  async call<T = Record<string, unknown>>(method: string, path: string, body?: unknown): Promise<T> {
    const text = await (await this.send(method, path, body)).text();
    return (text ? JSON.parse(text) : {}) as T;
  }

  #rows = (table: string) => `/tablesdb/${DATABASE}/tables/${table}/rows`;

  row = (table: string, id: string) => orNull(this.call<Row>("GET", `${this.#rows(table)}/${id}`));

  async find(table: string, { equal, either, before, after }: Filter, last: string | null = null) {
    const queries = [
      query("limit", undefined, [100]),
      ...(equal ? [query("equal", equal[0], [equal[1]].flat())] : []),
      ...(either ? [JSON.stringify({ method: "or", values: either[0].map((f) => ({ method: "equal", attribute: f, values: [either[1]] })) })] : []),
      ...(before ? [query("lessThan", before[0], [before[1]])] : []),
      ...(after ? [query("greaterThan", after[0], [after[1]])] : []),
      ...(last ? [query("cursorAfter", undefined, [last])] : []),
    ];
    // The number of all rows is counted only on request.
    return (await this.call<{ rows: Row[] }>("GET", `${this.#rows(table)}?total=false&${search(queries)}`)).rows;
  }

  async create(table: string, id: string, data: Record<string, unknown>) {
    await this.call("POST", this.#rows(table), { rowId: id, data });
  }

  async update(table: string, id: string, data: Record<string, unknown>) {
    await this.call("PATCH", `${this.#rows(table)}/${id}`, { data });
  }

  async remove(table: string, id: string) {
    await orNull(this.call("DELETE", `${this.#rows(table)}/${id}`));
  }

  async increment(table: string, id: string, field: string, max: number) {
    await this.call("PATCH", `${this.#rows(table)}/${id}/${field}/increment`, { value: 1, max });
  }

  async commit(operations: Operation[]) {
    const { $id } = await this.call<{ $id: string }>("POST", "/tablesdb/transactions", { ttl: 60 });
    await this.call("POST", `/tablesdb/transactions/${$id}/operations`, {
      operations: operations.map((o) => ({
        action: o.action,
        databaseId: DATABASE,
        tableId: o.table,
        rowId: o.row,
        // An empty object is refused.
        ...(o.data && { data: o.data }),
      })),
    });
    await this.call("PATCH", `/tablesdb/transactions/${$id}`, { commit: true });
  }

  user = (id: string) => orNull(this.call<User>("GET", `/users/${id}`));

  async users(after: string | null) {
    return (await this.call<{ users: User[] }>("GET", `/users?${page(after)}`)).users;
  }

  async removeUser(id: string) {
    await orNull(this.call("DELETE", `/users/${id}`));
  }

  async sessions(user: string) {
    return (await this.call<{ sessions: Record<string, unknown>[] }>("GET", `/users/${user}/sessions`)).sessions;
  }

  async saveFile(id: string, bytes: Uint8Array) {
    const form = new FormData();
    form.set("fileId", id);
    form.set("file", new Blob([bytes as BlobPart], { type: "image/jpeg" }), "image.jpg");
    await this.call("POST", `/storage/buckets/${BUCKET}/files`, form);
  }

  async file(id: string) {
    const response = await orNull(this.send("GET", `/storage/buckets/${BUCKET}/files/${id}/download`));
    return response && new Uint8Array(await response.arrayBuffer());
  }

  async files(after: string | null) {
    return (await this.call<{ files: StoredFile[] }>("GET", `/storage/buckets/${BUCKET}/files?${page(after)}`)).files;
  }

  async removeFile(id: string) {
    await orNull(this.call("DELETE", `/storage/buckets/${BUCKET}/files/${id}`));
  }

  async calls(time: string) {
    const queries = [query("lessThan", "$createdAt", [time]), query("limit", undefined, [100])];
    return (await this.call<{ executions: { $id: string }[] }>("GET", `/functions/api/executions?${search(queries)}`)).executions;
  }

  async removeCall(id: string) {
    await orNull(this.call("DELETE", `/functions/api/executions/${id}`));
  }
}
