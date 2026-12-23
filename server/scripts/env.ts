import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Appwrite } from "../src/appwrite.ts";

export const root = join(import.meta.dirname, "..");
/** Another file, for example `.env.cloud.local`, comes from MEDALCRAFT_ENV. */
const file = join(root, process.env.MEDALCRAFT_ENV ?? ".env.local");
process.loadEnvFile(file);

export function need(name: string): string {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is missing in ${file}`);
  return value;
}

export function remember(name: string, value: string) {
  const lines = readFileSync(file, "utf8").split("\n").filter((l) => l && !l.startsWith(`${name}=`));
  writeFileSync(file, [...lines, `${name}="${value}"`, ""].join("\n"));
  process.env[name] = value;
}

export const project = () => new Appwrite(need("MEDALCRAFT_URL"), need("MEDALCRAFT_PROJECT"), need("MEDALCRAFT_KEY"));
