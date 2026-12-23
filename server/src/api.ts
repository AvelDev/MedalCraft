// Function `api`: everything the application asks for. Only signed-in accounts may run it.
import { handle } from "./accounts.ts";
import { Appwrite } from "./appwrite.ts";

export type Context = {
  req: { method: string; path: string; headers: Record<string, string>; bodyText: string };
  res: { json(body: unknown, status?: number): unknown };
  log(text: string): void;
  error(text: string): void;
};

/** The address that Appwrite gives is `localhost` on a server for development, which is wrong inside a container. */
export const backend = (headers: Record<string, string>) =>
  new Appwrite(
    process.env.MEDALCRAFT_ENDPOINT || process.env.APPWRITE_FUNCTION_API_ENDPOINT || "",
    process.env.APPWRITE_FUNCTION_PROJECT_ID ?? "",
    headers["x-appwrite-key"] ?? "",
  );

function parse(text: string): Record<string, unknown> | null {
  if (!text) return {};
  try {
    const value: unknown = JSON.parse(text);
    return value && typeof value === "object" && !Array.isArray(value) ? (value as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}

export default async ({ req, res, error }: Context) => {
  const body = parse(req.bodyText);
  if (!body) return res.json({ error: "bad_request" }, 400);
  try {
    const user = req.headers["x-appwrite-user-id"] ?? "";
    const answer = await handle(backend(req.headers), user, req.method, req.path, body);
    return res.json(answer.body, answer.status);
  } catch (e) {
    // Without the request: it can hold an invitation or a picture.
    error(String(e));
    return res.json({ error: "server" }, 500);
  }
};
