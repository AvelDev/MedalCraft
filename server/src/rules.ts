// Checks of what a client sends. No input or output here.
import { createHash } from "node:crypto";

/** Accounts of the community. The free plan is enough for twice their expected activity. */
export const ACCOUNTS = 150;
/** The text shown in the application: apps/desktop/assets/terms.txt. */
export const TERMS = "projekt-2";
export const AVATAR_BYTES = 40 * 1024;
const AVATAR_SIDE = 512;
/** Each friend costs two or three reads whenever the list opens. */
export const FRIENDS = 50;
/** Invitations of one person that wait for an answer. */
export const SENT = 20;
/** Invitations that wait for one person. */
export const RECEIVED = 50;
/** The application repeats the status every 10 minutes. */
export const STATUS_LIFE = 15 * 60_000;
/** More often than that nothing is written. */
export const STATUS_PAUSE = 30_000;

const LETTERS: Record<string, string> = { ł: "l", đ: "d", ø: "o", ß: "ss", æ: "ae", œ: "oe", ı: "i" };

/** 3–20 Latin letters, digits, dots, underscores and hyphens, so that nicks cannot imitate one another with other alphabets. */
export function nick(value: unknown): string | null {
  if (typeof value !== "string") return null;
  const text = value.normalize("NFC").trim();
  return /^[\p{Script=Latin}0-9._-]{3,20}$/u.test(text) && /[\p{L}0-9]/u.test(text) ? text : null;
}

/** The name of a game as plain text in one line; `undefined` when it is not one. */
export function game(value: unknown): string | null | undefined {
  if (value === null) return null;
  if (typeof value !== "string") return undefined;
  const text = [...value.normalize("NFC").replace(/[\p{C}\s]+/gu, " ").trim()].slice(0, 64).join("").trim();
  return text || null;
}

/** Equal for nicks that look alike: „Żółw” and „zolw”. */
export function nickKey(value: string): string {
  const plain = value.normalize("NFKD").replace(/\p{M}/gu, "").toLowerCase();
  return [...plain].map((c) => LETTERS[c] ?? c).join("");
}

/** A nick to start with, made of the name from Discord; often empty. */
export function suggestNick(name: string): string {
  const text = name.normalize("NFC").trim().replace(/\s+/g, "_").replace(/[^\p{Script=Latin}0-9._-]/gu, "").slice(0, 20);
  return nick(text) ?? "";
}

/** Only this is stored, so a leaked table gives no invitations away. */
export function inviteId(code: unknown): string | null {
  if (typeof code !== "string") return null;
  const plain = code.toUpperCase().replace(/[^A-Z0-9]/g, "");
  return plain.length === 20 ? hash(`invite:${plain}`) : null;
}

/** Fits in an Appwrite identifier. */
export const hash = (text: string) => createHash("sha256").update(text).digest("hex").slice(0, 36);

/** The picture if it is a small JPEG without metadata. The application makes one from any file. */
export function avatar(value: unknown): Uint8Array | null {
  if (typeof value !== "string" || value.length > (AVATAR_BYTES * 4) / 3 + 4) return null;
  const bytes = Buffer.from(value, "base64");
  if (bytes.length > AVATAR_BYTES || bytes.length < 100) return null;
  if (bytes[0] !== 0xff || bytes[1] !== 0xd8 || bytes.at(-2) !== 0xff || bytes.at(-1) !== 0xd9) return null;
  // Walk over the segments up to the picture itself.
  let at = 2;
  let sized = false;
  while (at + 4 <= bytes.length) {
    const marker = bytes[at + 1]!;
    const length = bytes.readUInt16BE(at + 2);
    if (bytes[at] !== 0xff || length < 2) return null;
    if (marker === 0xda) return sized ? bytes : null;
    // Exif, XMP, comments: places where a location or a name of the computer hides.
    if ((marker >= 0xe1 && marker <= 0xef) || marker === 0xfe) return null;
    if (marker >= 0xc0 && marker <= 0xc2) {
      if (at + 9 > bytes.length) return null;
      const [height, width] = [bytes.readUInt16BE(at + 5), bytes.readUInt16BE(at + 7)];
      if (!height || !width || height > AVATAR_SIDE || width > AVATAR_SIDE) return null;
      sized = true;
    }
    at += 2 + length;
  }
  return null;
}
