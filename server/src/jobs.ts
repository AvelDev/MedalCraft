// Function `jobs`: runs every hour, nobody else may start it.
import { clean } from "./accounts.ts";
import { backend, type Context } from "./api.ts";

export default async ({ req, res, log }: Context) => {
  const everything = req.path === "/all" || new Date().getUTCHours() % 12 === 3;
  const done = await clean(backend(req.headers), everything);
  log(JSON.stringify(done));
  return res.json(done);
};
