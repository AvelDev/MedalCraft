# Local community server

Appwrite for working on accounts, on this computer only. Design and decisions: [server.md](server.md). Code: the `server/` folder.

You need: Docker with Compose 2, Node.js 22.18 or newer, about 20 GB of space, port 8090 free. The scripts assume Docker Desktop.

## Starting

```text
cd server
npm ci
npm run local -- up          # downloads images, checks for name and port conflicts, starts
node scripts/project.ts      # creates the console owner, the project and the key (once)
npm run deploy               # schema, permissions, functions; can be repeated
npm run invite -- 3          # three invitations valid for 14 days; the server knows only their hashes
```

In the app: Settings → Community, address `http://localhost:8090/v1`, project `medalcraft`.

- `up` generates the passwords and keys and saves them in `server/.env.local`. This file and the `server/.local/` folder are not in Git. The console password
  is there too (`MEDALCRAFT_CONSOLE_PASSWORD`); the console is at `http://localhost:8090`.
- `npm run local -- check` shows the exposed ports and fails when any of them is not on `127.0.0.1`. The stock Appwrite file opens
  80, 443, 8883 and 8084 to the whole network; `server/compose.override.yml` leaves only `127.0.0.1:8090`.
- Appwrite gets the Docker socket, so it can control every container on the computer. Run it only while you work.

## Stopping and removing

`npm run local -- stop` stops everything and keeps the data. `up` resumes.

`npm run local -- remove --yes` deletes the containers, networks, data volumes, `server/.env.local` and `server/.local/`. Functions run in containers
outside Compose; the script finds them by the names `exc1-medalcraft-…` and `job-medalcraft-…`. Images stay, because something else may use them. To list them:

```text
docker images | grep -E "appwrite|open-?runtimes|traefik|clickhouse|redis"
docker image rm <name:version>      # after looking at the list, without docker system prune
```

Versions used by this server: `appwrite/appwrite:2.8.1` (also `-worker-executions` and `-worker-mails`), `appwrite/new:1.2.401-self-hosted`, `appwrite/geo:0.3.2`,
`appwrite/browser:0.3.10`, `appwrite/postgres:0.1.0`, `ghcr.io/appwrite/exiftool:0.1.1`, `ghcr.io/appwrite/autogravity:0.0.11`,
`openruntimes/executor:1.3.12`, `openruntimes/node:v5-22`, `ghcr.io/open-runtimes/orchestrator/{orchestrator,job-sidecar}:5.0.0`,
`traefik:3.8`, `clickhouse/clickhouse-server:26.4.3-alpine`, `redis:7.4.7-alpine`.

## Signing in with Discord

The owner of the Discord application does this. **The client secret is a password: do not paste it into a chat, the repository or an issue.**

1. Open <https://discord.com/developers/applications>, choose **New Application** and name it “MedalCraft”.
2. In the **OAuth2** tab click **Add Redirect** and enter exactly:
   `http://localhost:8090/v1/account/sessions/oauth2/callback/discord/medalcraft`. Save.
3. Copy the **Client ID**. Click **Reset Secret** and copy the **Client Secret**.
4. Open `server/.env.local` in an editor and add two lines:
   ```text
   MEDALCRAFT_DISCORD_ID="…"
   MEDALCRAFT_DISCORD_SECRET="…"
   ```
5. Run `npm run deploy`. It should print “Discord is on.”.
6. In the app choose Settings → Community → Sign in with Discord.

The button names in the Discord panel may have changed; the redirect address was read from a running server. On Appwrite Cloud the beginning of the address will be different,
and you enter the secret in the Appwrite console (Auth → Settings → Discord). You don't need a bot or extra permissions.

## Tests

```text
npm run check        # types
npm test             # functions on an in-memory server; the CI workflow runs this too
npm run test:live    # a running local server: permissions, forged identity, races, deletion
```

The live tests create made-up people and clean up after themselves. Sign-in is tested by `test/oidc.ts`, a fake OpenID Connect provider on `127.0.0.1:8091`,
turned on in Appwrite only for the test. The app knows only Discord.

Appwrite limits sign-in attempts from one address per hour. After several runs in a row the first two tests fail with error 429; you have to wait.

`npm run test:live` also prints the number of database reads and writes for the friends and status operations.

You can go through the whole sign-in in the app without Discord and without a real browser. The development build (`debug`) writes the sign-in address to the file
from `MEDALCRAFT_TEST_BROWSER` instead of opening it, and `node test/browser.ts <file> [name | deny | state]` completes the sign-in on the fake provider.
The release build does not have this variable.
