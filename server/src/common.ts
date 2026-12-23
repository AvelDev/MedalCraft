// What the parts of the function `api` share.
import { AppwriteError, type Backend } from "./appwrite.ts";
import { hash } from "./rules.ts";

export const HOUR = 3_600_000;
export const DAY = 24 * HOUR;

export type Answer = { status: number; body: Record<string, unknown> };
export const ok = (body: Record<string, unknown> = {}): Answer => ({ status: 200, body });
export const no = (status: number, error: string): Answer => ({ status, body: { error } });
export const is = (e: unknown, status: number) => e instanceof AppwriteError && e.status === status;
export const time = (ms: number) => new Date(ms).toISOString();
/** Before trying again what somebody else has changed meanwhile. */
export const pause = () => new Promise((r) => setTimeout(r, 50 + Math.random() * 200));

/** False when the account has used up its share. The counter disappears after the period. */
export async function allowed(db: Backend, user: string, what: string, max: number, period: number, now: number) {
  const window = Math.floor(now / period);
  const id = hash(`${what}:${user}:${window}`);
  for (let attempt = 0; attempt < 3; attempt += 1) {
    try {
      await db.increment("counters", id, "count", max);
      return true;
    } catch (e) {
      if (is(e, 400)) return false;
      if (!is(e, 404)) throw e;
    }
    try {
      await db.create("counters", id, { count: 1, expires_at: time((window + 1) * period) });
      return true;
    } catch (e) {
      // Another request was first.
      if (!is(e, 409)) throw e;
    }
  }
  return false;
}
