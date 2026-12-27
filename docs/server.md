# Community server: design

This is the accepted design. Built so far, on a local test server: accounts, friends and the “in game” status. The clip page, publishing, comments, feed, moderation and the move to Appwrite Cloud are plans.
Numbers and sources were checked on December 23, 2026; the [list of sources](#sources) is at the end, and the text refers to them by number, for example [1].

## Summary

**Recommendation.** Accounts, clip descriptions, comments and thumbnails are kept in Appwrite. The video stays on the author's Google Drive, which
the app already supports. A clip link leads to a MedalCraft page with the Google player. This costs 0 PLN and is enough for about
300 active people; the start has a limit of 150 accounts and invitations. We test on Appwrite in Docker and then move to Appwrite Cloud.

**The most important limit.** Videos do not fit in the free Appwrite Cloud. 5 GB of transfer a month [1] is about
333 plays of a 15 MB clip, for everyone together. With our assumptions it runs out at **7 active people**.
Above the limit Appwrite cuts off the whole API [2], so accounts and comments stop working too.

A second piece of bad news follows: **a link pasted on Discord shows a picture and a title, but not a player**. Discord needs the address
of the video file itself [3], and Google Drive does not provide it for that purpose. The existing “Copy file” still puts the video in Discord itself.

### Decisions

Items 4 and 7 are still open, and so is everything marked ⚖.

| # | Question | Decision |
| --- | --- | --- |
| 1 | Which variant? | Hybrid: Appwrite and the author's Google Drive |
| 2 | Is a card with a picture on Discord enough, with the player only on the clip page? | Yes. A player in Discord would need paid file storage or the free Pro plan for open source projects ([below](#what-to-do-when-space-runs-out)) |
| 3 | Monthly cost limit? | 0 PLN, without giving a card. Up to 150 accounts, by invitation |
| 4 | Who looks into the Appwrite console at least once a week? Without it the project is paused after 7 days and deleted after 90 more [4][5] | **Open.** An automated visit is being considered; how is not settled ([below](#open-before-moving-to-cloud)) |
| 5 | How do people sign in? | Discord only. An application has to be created in the Discord panel |
| 6 | From what age? | 16, to be confirmed by a lawyer ⚖ |
| 7 | Who is named as the data controller and the contact for reports? | **Open.** Recommendation: the owner, with a separate e-mail address only for this purpose |
| 8 | When are strangers let in? | Only after moderation, export and account deletion are complete and after a talk with a lawyer. Before that only friends with an invitation |
| 9 | Where is the server code kept? | In this repository, in the `server/` folder |

The test Appwrite runs in Docker on a developer's computer: about 20 GB, access to the Docker socket, `localhost` only.

### Open before moving to Cloud

**The weekly visit to the console.** Automating it needs two things that do not exist: a scheduled task and access to the owner's Appwrite
account. None of this is automated. To be settled: whether to give anyone or anything access to the owner's account and how to limit it,
whether such a visit counts as activity at all and is not a way around the pausing, which we do not want ([part 2](#limits-of-the-free-appwrite-cloud-plan)),
and who reacts when the task does not run. Without an answer we do not move to Cloud. This does not affect the local server.

## 1. Comparison of variants

| | A. Everything in Appwrite Cloud Free | B. Own Appwrite on a computer | C. Google Drive links only | D. Hybrid (recommended) |
| --- | --- | --- | --- | --- |
| Cost | 0 PLN, but up to about 7 people | Electricity, a permanent connection, usually a domain | 0 PLN | 0 PLN up to about 300 people |
| Accounts, feed, comments | Yes | Yes | No | Yes |
| Discord | Player | Player, when the computer is on | Ordinary Google card | Picture and title of the clip; player on the page |
| Who sees the clip | Guarded by the server | Guarded by the server | Everyone with the link | The server guards the page, the file on Drive is visible to everyone who knows its address |
| Withdrawing a publication | At once, we delete the file | At once, we delete the file | The author turns off sharing | The page disappears at once, and the author's app turns off sharing on Drive |
| Work | Little | Updates, backups, security, a computer on around the clock | Ready | Limits and a weekly visit to the console |
| Main risk | One popular clip turns everything off | A home IP address is public, a failure of the home connection takes the service down | No moderation or community | Dependence on two providers |

**Variant B stays only for tests.** The vendor itself writes that an own server often costs more once you count the time [6].

### What to know about Google Drive

- **Embedding.** A page can include the Drive preview (`/preview`). This is a common practice, but we found no official guarantee
  from Google: *unconfirmed*, to be checked before the clip page is built.
- **Direct file.** The API gives `webContentLink`, a link for downloading in a browser [7]. It is not described as an address for playing
  on other pages. We do not treat it as a source for Discord.
- **Limits.** Google mentions a playback limit for people who are not signed in and a processing time after upload [8], but gives no numbers.
  A popular clip may therefore stop working for some time.
- **Space.** A free account has 15 GB, shared with Gmail and Photos [9]. That is about 250 clips of 60 MB.
- **Permissions.** The `drive.file` scope covers only the files of this app and is not sensitive [10], so full verification is not
  required [11]. The Google project must be switched from “Testing” to “In production” though: test mode has a limit of 100 people [12],
  and access to Drive expires in it after 7 days [13].
- **The author's privacy.** Google may show viewers the name of the author's account. *Unconfirmed*; check it on a test account
  and warn before the first publication.
- **API cost.** The normal tier stays free also after the changes of April 1, 2027 and issues no bills [14].

### What to know about Discord

- It needs `og:video` with a path to an `.mp4`, `.webm` or `.mov` file over HTTPS, and `og:image`. Discord does not run JavaScript,
  and fetching the page together with measuring the video must fit in 10 s. The page can have up to 50 MB of data [3].
- The size limit of the video itself is not given. The number 100 MB circulates on forums: *unconfirmed*.
- Discord fetches the file from our server, so this transfer counts against us. Later it may serve the video through its own proxy
  (the `proxy_url` field [15]). How long it keeps the copy: *unconfirmed*. The calculations count every play as a full file.
- The card is remembered for about 30 minutes [3]. A withdrawn clip may therefore still have a picture in the conversation for a while, and we cannot delete the copy in Discord.

## 2. Space and transfer

### Limits of the free Appwrite Cloud plan

| What | Limit | Above the limit |
| --- | --- | --- |
| Transfer | 5 GB a month [1] | The API refuses access until the end of the period [2] |
| Storage | 2 GB [1] | No more file uploads until something is deleted [2] |
| One file | 50 MB [1] | File refused |
| Active users | 75,000 a month [1] | No new accounts [2] |
| Database reads / writes | 500,000 / 250,000 a month [1] | Requests are throttled [16] |
| Function executions | 750,000 and 100 GB-hours a month [1] | Functions turned off [2] |
| Realtime | 250 connections at once, 2 million messages [1] | Realtime turned off [2] |
| Projects | 2, with shared limits [1] | – |
| In a project | 1 database, 1 bucket, 2 functions, unlimited sites [1] | – |
| Scheduled tasks | not more often than every 60 minutes [1] | – |
| Backups, own SMTP, image transformations | none [1] | – |
| Own domain | 1 per organization, the domain itself is paid [1] | – |

- The limits are shared by both projects, so a second project gives nothing. The Appwrite documentation still says 3 buckets
  and 5 functions in one place [2]; we go by the stricter price list.
- One read is one row, not one query. A list of 20 clips is 20 reads [16].
- The “activity” that protects against pausing is work in the console [4]. The description implies that user traffic alone is not enough.
  We do not intend to get around it with automation.

### Assumptions

We have no real users, so these are estimates. A “person” is someone active in a given month. 1 GB = 1000 MB.

| Assumption per person and month | Value |
| --- | --- |
| Published clips | 4 |
| Views of one clip | 10, plus one fetch of the card by Discord |
| Clip for the web | 30 s at 4 Mbps, which is 15 MB |
| Clip picture, thumbnail, page, avatar | 40 KB, 15 KB, 10 KB, 10 KB |
| Visits to the community | 15, each with 2 feed pages of 20 clips and 30 other rows |
| Repeated downloads | 40% of thumbnails and 80% of avatars come from the app's cache |
| Storage time | hybrid: 12 months; videos in Appwrite: 1 month |
| “In game” status | turned on by 30% of people, 40 hours of play, a signal every 10 minutes |
| Friends list | 10 people, opened at every visit to the community; included in the “30 other rows” |

```text
videos, transfer  = clips × size × (1 upload + 1 Discord + 10 views)         = 4 × 15 MB × 12 = 720 MB
videos, storage   = clips × size × months                                    = 4 × 15 MB × 1  =  60 MB
hybrid, transfer  = pictures at upload 0.22 + Discord cards 0.20 + clip pages 2.00
                    + thumbnails 5.40 + avatars 0.60 + data 0.63             =   9.05 MB
hybrid, storage   = 4 × 12 × 55 KB + 30 KB of avatar                         =   2.67 MB
database reads    = 15 × (40 + 30) + 40 clip pages × 12 + 60 at writes
                    + status 0.3 × 240                                       =  1662
database writes   = 112 + status 0.3 × 240 + list counters 15 + their clean-up 15
                    + first and last signal 12                               =   226
executions        = 15 × 5 + 4 + 30 + 40 clip pages + 72 status              =   221
number of people  = plan limit / use per person
```

### Result

| Per month | 100 people | 1,000 people | 10,000 people | Free is enough for |
| --- | --- | --- | --- | --- |
| **Videos in Appwrite:** transfer | 72.9 GB | 729 GB | 7.29 TB | **6 people** |
| storage | 6.0 GB | 60 GB | 603 GB | 33 people |
| **Hybrid:** database reads | 166 thousand | 1.66 million | 16.6 million | **300 people** |
| transfer | 0.9 GB | 9.1 GB | 90.5 GB | 552 people |
| storage after a year | 0.27 GB | 2.7 GB | 26.7 GB | 749 people |
| database writes | 23 thousand | 226 thousand | 2.26 million | 1,106 people |
| executions | 22 thousand | 221 thousand | 2.21 million | 3,393 people |

- **The free plan ends at the 7th person with videos and at about the 300th in the hybrid.** Database reads run out first, not transfer.
- When people are twice as active, the hybrid ends at 150 people, and at half the activity at 601. Hence the limit of 150 accounts.
- **100 people fit, 1,000 and 10,000 do not.**
- A default MedalCraft recording (16 Mbps) has 60 MB per 30 s, so it would not even pass the 50 MB file limit. About 25 s fits in 50 MB.
- The only case in which videos fit in Free is a small group of a few people.

**Measured** on a local Appwrite. A read is every returned row and every empty list, a write is every change in a transaction.

| Operation | Reads | Writes |
| --- | --- | --- |
| List of 10 friends, nobody online / three online | 22 / 24 | 1 |
| Invitation (grows with the number of friends, 10 here) | 13 | 2 |
| Accepting an invitation (as above) | 16 | 3 |
| Withdrawing an invitation | 2 | 3 |
| Blocking | 3 | 3 |
| Status: first signal / next one / turning off | 1 / 1 / 0 | 2 / 1 / 1 |

The first estimate did not count the read at every status signal, the list counters or their clean-up. That is why reads grew from 1590 to 1662 and writes from 184 to 226.

### Limits and behavior of the app

| Limit | Value | Why |
| --- | --- | --- |
| Accounts | 150 | A reserve for twice the activity |
| Publications | 20 a month and 100 visible at once per account | With 150 accounts the pictures take about 0.83 GB, and 1.6 GB of 2 GB at worst |
| Clip | up to 5 minutes and 500 MB on the author's Drive | Fast upload |
| Picture and thumbnail | 80 KB and 25 KB | Transfer |
| Comments and likes | 30 and 200 a day per account | Reads, spam |
| Friends | 50 friends, 20 sent and 50 received invitations at once | Reads, spam |
| Friend requests to the server | 200 lists, 30 invitations and 100 changes a day; status at most every 30 s | Guessing nicknames, spam |

The server function will keep its own monthly counter (once publishing is built), because the limit must not be exceeded silently:

1. **From 80%** there are no new accounts or publications. The app says: “The community has reached its monthly limit. Publishing returns in the next period”.
2. **From 95%** the feed shows the last saved list, and the “in game” status turns off.
3. **After Appwrite cuts access** the app shows “The community is unavailable”. The library, recording, “Copy file” and links
   to Google Drive keep working. Waiting publications stay in the queue and are not retried in a loop.

### What to do when space runs out

| Way | Cost | Notes |
| --- | --- | --- |
| Appwrite program for open source | 0 PLN | The Pro plan for free. It requires, among other things, 100 stars and 15 contributions on GitHub; Appwrite decides [17] |
| Pro plan | from 25 USD a month [1] | Hybrid for 1,000 people: about 25 USD, for 10,000: about 35 USD. With videos for 10,000: about 841 USD |
| Videos in Cloudflare R2 | 10 GB free, transfer for 0 PLN [18] | Gives a player in Discord. It needs an activated subscription [19] and an own domain [20], and going over the limit costs money, so today it does not meet the condition of 0 PLN |

The amounts are calculated from the price list [1], without taxes. The Pro plan includes 2 TB of transfer and 150 GB [1], so after joining the program we can return to a player in Discord.

## 3. Structure

```text
App ──(session)──► “api” function ──► database and pictures in Appwrite
    │                                          ▲
    └──(Google token)──► the author's Drive    │
                              ▲                │
Browser, Discord ──► “www” site ───────────────┘   (the Drive player only after a click)
```

- **The clip page** runs in Appwrite Sites with server-side rendering, because Discord reads only ready HTML. The address at the start
  is a free `*.appwrite.network` domain [21].
- **Two functions**, because that is what the plan gives: `api` handles all requests, `jobs` cleans up every hour. Both and the site are in TypeScript,
  one language for the whole server.
- **Repository.** The `server/` folder next to the app, outside the Cargo workspace. A change of the API and the app then goes into one commit, and building the app
  does not need Node.js. The database schema is in `server/schema.ts` and reaches the server with the script
  `npm run deploy`. Not the Appwrite CLI: it writes the API key to the user's global settings and can delete columns.
- **In the app** a new port in `crates/core` and an adapter in `crates/cloud`. The queue from `crates/engine/src/uploads.rs` still sends files to Drive;
  after it comes a “publish the description” step.

### Switching the server

Two settings: the API address and the project ID, for example `http://localhost:8090/v1` or `https://fra.cloud.appwrite.io/v1` (Frankfurt).
Unencrypted `http` is allowed only for `localhost`. The session in the system store is saved separately for each pair, so changing
the server does not send it to the wrong place.

The API is the same in both versions [6], but there are differences:

| | Cloud Free | Own (2.8.1, December 18, 2026 [22]) |
| --- | --- | --- |
| Firewall with rules | 2 rules [1] | Announced, not confirmed in 2.8.1 [23] |
| CDN | Yes | No [24] |
| File limit | 50 MB | 30 MB by default, can be changed [25] |
| Rate limits | On | Must be turned on [26] |
| Backups | None | Your own |
| Requirements | – | 2 cores, 4 GB RAM, 2 GB swap, Docker Compose 2 [22] |

Appwrite can move accounts, the database, files, functions and sites both ways, but your own server must then be reachable from the internet,
and creation dates are reset [27]. **We do not move test data**: we load the schema to Cloud and start from zero. Dates are kept
in our own `created_at` fields.

### Tables

All tables have **empty permissions**: the client neither reads nor writes them directly. Appwrite permissions only grant access,
they cannot take it away from one person [28], so the function has to check blocking and hiding.

| Table | Fields | Indexes |
| --- | --- | --- |
| `profiles` (id = account id) | nick, nick_key, avatar, version of the terms, created_at; later description, status_enabled and state | nick_key (unique) |
| `invites` (id = hash of the code) | uses_left, expires_at | expires_at |
| `clips` | author_id, author's nick, title, game, visibility, link_id, drive_file_id, length, dimensions, picture, thumbnail, state, likes, comments, created_at | link_id (unique); visibility+state+date; game+visibility+state+date; visibility+state+likes; author+date |
| `reactions` | clip_id, user_id, kind (like, saved), created_at | clip+user+kind (unique); user+kind+date |
| `comments` | clip_id, author_id, nick, text up to 500 characters, moment in the clip, state, created_at | clip+date; author+date |
| `relations` (id = hash of both accounts) | one row per pair: one_id, two_id, state (friends, invitation from the first or the second person, none), a block by each side, the nick of each from the invitation or block, version, changed_at | one_id; two_id |
| `status` (id = account id) | game, expires_at | expires_at |
| `notifications` | user_id, kind, actor_id, clip_id, read, created_at | user+date |
| `reports` | target, reporter or e-mail, reason, text, state, created_at | state+date; target |
| `moderation_log` | report, target, moderator, action, justification, created_at | target+date |
| `counters` (id = hash: what, who, period) | number, expires_at; the `accounts` row counts accounts | expires_at |
| `deletions` (id = account id) | done, created_at | done; created_at |

`profiles`, `invites`, `relations`, `status`, `counters` and `deletions` are built; the others are added together with the features that need them. The invitation, the place in the limit and the profile
change in one transaction, so one person gets the last place, and a failed attempt does not use up the invitation.

**A pair of people is one row.** Two invitations sent at the same time, or a block while an invitation is being accepted, hit the same row, and `version` lets only
one change through; the other starts again. Separate rows for an invitation, a friendship and a block could give contradictory states. Following will be added later
as extra fields.

One bucket, `images`, for pictures and avatars, also without write permission for the client. Today it is fully closed, and the `api` function returns your own avatar. Pictures of public and “with a link” clips will be readable
by everyone who knows the random ID. Pictures of “for friends” clips are opened by a short-lived file token [29].

### Operations

| Operation | Way |
| --- | --- |
| Sign-in, session, sign-out | The app directly to Appwrite Auth |
| Uploading, sharing and unsharing a video | The app directly to Google Drive, with the author's token |
| Profile, publication, change of visibility, withdrawal | `api` function |
| Feed, search, profile, clip page in the app | `api` function, 20 items at a time, with a cursor |
| Like, save, comment, follow, invitation, block, status | `api` function; counters in a transaction |
| Report, moderation, export, account deletion | `api` function |
| Clip page in a browser | `www` site, only public and “with a link” clips |
| Deleting expired data, finishing account deletions | `jobs` function, every hour |

- **A feed without an algorithm:** “For you” is the newest public clips, “Following” the newest from people you follow, “Popular now”
  the most likes in the last 7 days.
- **We do not use Realtime.** The app refreshes a view when it opens and on request. This saves the connection limit and reads.
- **“For friends”** decides to whom we show the clip and its address. It does not protect the file: a friend can pass on the Drive address. The app says so when you choose.

### Friends, blocks and status

- **Search only by the full nickname**, when inviting. There is no search or list of people. The app gets the ID of the relation, never of the account.
- **A blocked person sees the same as after being removed from friends.** The server accepts their new invitation as sent, but the recipient does not see it.
  After unblocking the invitation appears. The nickname of a non-friend on the list is the one from the moment of the invitation or block, so a change of nickname reveals nothing.
- **Online** means: the MedalCraft window is open or a game is running. The tray icon alone sends nothing.
- **Status** is one row per account, overwritten. There is no history of games. The server does not show an expired one, and `jobs` deletes it.
- **Consent is per account and computer.** Signing out, deleting the account and changing the server turn the status off in the app.

Known limits: the limits of friends and invitations can be exceeded by a few with requests sent at the same moment; a person who deletes their account and gets
a new invitation to MedalCraft avoids old blocks; whoever accepted an earlier version of the terms is not asked again (to be settled before strangers are let in ⚖).

### Signing in

1. The app opens the browser and listens on a random `localhost` port, just as it does for Google.
2. Appwrite handles the sign-in with the provider and sends back a one-time secret, which the app exchanges for a session at once.
3. The app checks the random `state`, which Appwrite returns unchanged also after a refusal. The session goes to the system store.

**This is not PKCE between the app and Appwrite.** This way of signing in does not have it in Appwrite; `state`, `localhost` and the one-time secret protect us [30].
Appwrite as an OAuth2 server gives full PKCE with any `localhost` port [31], but it needs its own consent page and its upkeep.
We recommend the simpler way.

**Checked on Appwrite 2.8.1:** after adding the `localhost` platform, the return works on any port, also under `127.0.0.1`, and a foreign address gets 400.
The secret is valid for a minute and works once. The exchange returns the session only in the `a_session_<project>` cookie; the `secret` field is empty. The app reads it
and sends it on in the `X-Appwrite-Session` header.

## 4. Security

| Secret | Where it is |
| --- | --- |
| Discord client secret | Sign-in settings in the Appwrite project |
| API key of the functions and the site | Temporary, created by Appwrite for each call, with minimal permissions [32] |
| Password to the Appwrite console | The owner's password manager, with two-factor sign-in |
| User session, Google token | System store on the user's computer |
| Keys of the local Appwrite | `server/.env.local`, outside Git |

**The client never gets:** the API key, the client secret, someone else's e-mail, other people's block lists, the Drive address of a clip it is not allowed to see,
or the text of reports. The server never gets the author's Google token.

- **Identity** is taken by the function from a header added by Appwrite, never from the body of the request. Every operation checks the owner.
- **Rate limits.** Our own counters in `counters` per account. One firewall rule limits `api`, the other the `www` site; the plan gives no more.
- **Abuse.** Invitations, an account limit, a Discord account, no attachments or clickable links in comments. The function accepts only
  a Drive ID, not any address, and builds the player address itself.
- **Exhausting the limit** by someone malicious is possible. A small attack surface (pictures only) reduces this risk but does not remove it.
- **A block** works both ways: a blocked person does not see the profile, clips, comments or status. They can still open a public clip
  in a browser without signing in. The app must say this plainly.
- **Unlisted links** have a random 128-bit ID, are not indexed (`noindex`) and do not appear in the feed or on the profile. The Google
  player loads after a click, so opening the page alone reveals nothing to Google.
- **Revoking a link:** the server answers 404 at once and deletes the pictures, and the author's app removes the “anyone with the link” permission on Drive. Without a network
  or after signing out of Google the app shows “The video still has an open link on Google Drive” and tries again. Publishing again gives a new link.
- **What revoking does not undo:** downloaded copies and copies in Discord. A browser may also keep the picture for up to 45 days [33].
- **Metadata.** Before publication a copy is made without paths, the computer name and program data; the file name on Drive is neutral.

## 5. Privacy and moderation

This is a technical description, **not legal advice**. The ⚖ sign marks a matter for a lawyer.

| Data | Why | How long |
| --- | --- | --- |
| Discord account ID, e-mail, nickname, avatar | Sign-in and profile. Appwrite always asks Discord for the e-mail; we show it to nobody | Until the account is deleted |
| Clip descriptions, pictures, Drive address | Clip page | Until the publication is withdrawn |
| Comments, likes, friends, blocks | Community features | Until deleted or the account ends |
| Status and name of the game | Friends see that you are playing. Off by default, and then nothing is sent | Valid for 15 minutes, deleted up to an hour later |
| Notifications | List in the app | 30 days |
| IP address | Saved by Appwrite: in sessions and in the log of function calls. Our counters are per account, without the IP | In sessions until sign-out or account deletion. `jobs` deletes log entries older than an hour ([details](#ip-addresses-after-an-account-is-deleted)) |
| Reports and moderation decisions | Appeals and proof of action ⚖ | 12 months ⚖ |
| Consent to the terms | Proof of acceptance | Until the account ends ⚖ |

- **What we do not collect:** files from the library, the list of games, play time, hardware data and usage statistics.
- **Region:** Frankfurt [34]. Appwrite provides a data processing agreement (DPA) to sign [35] ⚖.
- **Export:** a button in the settings saves a JSON file with your own data. Videos are already on the author's Drive.
- **Account deletion:** the profile and clips disappear at once, `jobs` deletes the rest within 24 hours at most. The app separately offers to delete the videos from Drive
  and by default does not touch the files. Clips on the disk stay.
- **Backups:** the Free plan has none [1]. We propose an encrypted export of the database to the owner's disk once a week, during the visit to the console.
  We keep the last 4, so deleted data disappears from backups within 28 days. After a backup is restored, `deletions` repeats the deletions; this table is kept outside the backup. The export also uses reads.
  Appwrite additionally keeps its own emergency backups for 7 days [36].
- **Age:** the threshold of 16 comes from Art. 8 GDPR for a child's consent; a country can lower it to 13 [37]. Whether consent is the right basis here
  and whether asking about age is enough ⚖.
- **Terms and privacy policy** in plain language, because users may be minors ⚖.

### IP addresses after an account is deleted

Checked on a local server. After an account is deleted, it is not in the PostgreSQL database. The call log (account ID, IP address, time) is kept
by Appwrite separately, in ClickHouse. An entry deleted through the API is invisible at once, but it disappears from the disk only after twice the retention time, by default after 28 days.
Locally we set 10 hours, so it is deleted after about a day. **On Cloud we have no influence on this**: before moving there we have to check how long Appwrite
keeps such a log and put it in the privacy policy ⚖.

### Moderation

Every clip, comment and profile has “Report”, and the form on the clip page works without an account. Reported content can be hidden with one click.
Every decision has a justification and goes to the history, and the author is informed and can appeal. At the start the owner is the moderator;
the goal is an answer within 72 hours. **Hiding a clip does not delete the video from someone else's Drive**; that has to be reported to Google.

The EU Digital Services Act (DSA) requires hosting companies, among other things, to have a contact point (Art. 11–12), clear rules (Art. 14), reporting of illegal
content (Art. 16), justified decisions (Art. 17) and notification of serious crimes (Art. 18). The exemption of small companies in Art. 19 covers another part of the rules [38].

**Questions for a lawyer** ⚖: whether a free hobby service is covered by the DSA; legal bases for processing and age; terms, policy and processing agreements;
music and picture from games; voices of other people in a microphone recording; retention periods; handling content that involves children.

## 6. Tests on a local Appwrite

Instructions, including removal: [server-local.md](server-local.md).

- **Space:** the main images are about 3 GB to download (the sum of the compressed sizes of 10 images from Docker Hub). We estimate 8–10 GB after extraction,
  so we reserve **20 GB**. Appwrite gives no disk requirement.
- **A separate Compose project** `medalcraft-appwrite`, version 2.8.1 pinned, 16 containers [23], with `DO_NOT_TRACK=1`, because the installer sends a report by default [22].
- **This computer only:** port `127.0.0.1:8090`. The default file exposes ports 80, 443, 8883 and 8084 to the whole network, so the override closes them.
- **Access to Docker.** Appwrite gets the Docker socket to run functions, so it can control every container on the computer. A separate Compose
  project does not isolate this. The file also uses fixed names (`appwrite`, `gateway`, `runtimes`), so before starting we check that nothing uses them.
- **Removal:** `npm run local -- remove --yes`, without `docker system prune`.
- **Data:** made-up people, synthetic clips, a separate `MEDALCRAFT_CONFIG`. A fake Drive from the existing tests stands in for the video.

| Test | Expected result |
| --- | --- |
| Requests directly to the tables and the bucket, with and without a session | Refused |
| Someone else's clip: change, withdrawal, Drive address of a “for friends” clip | Refused |
| Block, status turned off | No data in the response or in the database |
| Clip page fetched without JavaScript | Complete `og:title` and `og:image`; 404 after withdrawal |
| 150 artificial people, a month of traffic | Measured reads not above the estimate |
| Counter at 80%, 95% and the server off | Messages from part 2, recording works |
| Account deletion and restoring a backup | Nothing of the account is left |

Some things cannot be checked locally: the card on the real Discord (it does not see `localhost`), the plan limits, the CDN and pausing. This is the first checklist after moving to Cloud.

## 7. What we do not do, and risks

**We do not do:** videos in Appwrite Cloud Free, private messages, live notifications, a recommendation algorithm, ads, telemetry, payments,
automatic publishing, friend icons on the sidebar, view counting, ways around the pausing of the project or extra free Appwrite accounts.

| Risk | What we do |
| --- | --- |
| A forgotten visit to the console and a paused project | [To be settled](#open-before-moving-to-cloud) before moving to Cloud; the local app keeps working |
| Appwrite changes the free plan | Schema and code in the repository, a weekly export, portability to our own server |
| Limit used up before the end of the month | Thresholds of 80% and 95%, an account limit |
| Google blocks a popular clip or embedding | A message with a link to Drive; a trial before the clip page is built |
| People expect a player in Discord | “Copy file”; later the open source program or R2 |
| The author's Google account name is revealed | A check on a test account and a warning |
| Moderation is too much for one person | Invitations, a small account limit, publications can be turned off |
| The estimates are guesses | A measurement after 2 weeks and corrected limits |

**Unconfirmed:** the video size limit and copy time in Discord; the stability of embedding from Drive, playback limits and the visibility of the author; whether sending data
counts toward Appwrite transfer (we assumed it does); whether the database counts toward the 2 GB; the exact error code after a limit is used up; the size of the extracted Docker images.

## Sources

All checked on December 23, 2026.

1. [Appwrite pricing](https://appwrite.io/pricing) ([text version](https://appwrite.io/pricing.md))
2. [Appwrite: the Free plan and what happens above the limits](https://appwrite.io/docs/advanced/billing/free)
3. [Discord: link previews](https://docs.discord.com/developers/link-previews/overview)
4. [Appwrite: pausing after 7 days](https://appwrite.io/changelog/entry/2026-02-20-1)
5. [Appwrite: deletion after 90 days of pausing](https://appwrite.io/changelog/entry/2026-06-29)
6. [Appwrite: self-hosting and Cloud](https://appwrite.io/docs/advanced/self-hosting)
7. [Google Drive: downloading files](https://developers.google.com/workspace/drive/api/guides/manage-downloads)
8. [Google Drive: playing videos](https://support.google.com/drive/answer/2423694?hl=en)
9. [Google: 15 GB per account](https://support.google.com/drive/answer/9312312?hl=en)
10. [Google Drive: scopes](https://developers.google.com/workspace/drive/api/guides/api-specific-auth)
11. [Google: app verification](https://support.google.com/cloud/answer/13463073?hl=en)
12. [Google: test mode](https://support.google.com/cloud/answer/15549945?hl=en)
13. [Google: token expiry](https://developers.google.com/identity/protocols/oauth2)
14. [Google Drive: API limits and charges](https://developers.google.com/workspace/drive/api/guides/limits)
15. [Discord: structure of the video preview](https://docs.discord.com/developers/resources/message)
16. [Appwrite: counting reads and writes](https://appwrite.io/docs/advanced/billing/database-reads-and-writes)
17. [Appwrite: open source program](https://appwrite.io/docs/advanced/billing/oss)
18. [Cloudflare R2: pricing](https://developers.cloudflare.com/r2/pricing/)
19. [Cloudflare R2: getting started](https://developers.cloudflare.com/r2/get-started/)
20. [Cloudflare R2: public files](https://developers.cloudflare.com/r2/buckets/public-buckets/)
21. [Appwrite Sites: domains](https://appwrite.io/docs/products/sites/domains)
22. [Appwrite: installation and requirements](https://appwrite.io/docs/advanced/self-hosting/installation), [releases](https://github.com/appwrite/appwrite/releases)
23. [Appwrite 2.0 self-hosted](https://appwrite.io/blog/post/appwrite-2-self-hosted), [firewall](https://appwrite.io/docs/products/firewall)
24. [Appwrite: CDN](https://appwrite.io/docs/products/network/cdn)
25. [Appwrite: environment variables](https://appwrite.io/docs/advanced/self-hosting/configuration/environment-variables)
26. [Appwrite: rate limits when self-hosting](https://appwrite.io/docs/advanced/self-hosting/production/rate-limits)
27. [Appwrite: moving to Cloud](https://appwrite.io/docs/advanced/migrations/self-hosted)
28. [Appwrite: permissions](https://appwrite.io/docs/advanced/security/permissions)
29. [Appwrite: file tokens](https://appwrite.io/docs/products/storage/file-tokens)
30. [Appwrite: OAuth2 sign-in](https://appwrite.io/docs/products/auth/oauth2), [2.8.1 code](https://github.com/appwrite/appwrite/blob/2.8.1/src/Appwrite/Platform/Modules/Account/Http/Account/Tokens/OAuth2/Get.php)
31. [Appwrite as an OAuth2 server](https://appwrite.io/docs/products/auth/oauth-server)
32. [Appwrite Sites: temporary key](https://appwrite.io/docs/products/sites/develop), [Functions](https://appwrite.io/docs/products/functions/develop)
33. [Appwrite 2.8.1: file headers](https://github.com/appwrite/appwrite/blob/2.8.1/src/Appwrite/Platform/Modules/Storage/Http/Buckets/Files/View/Get.php)
34. [Appwrite: regions](https://appwrite.io/docs/products/network/regions)
35. [Appwrite: GDPR and DPA](https://appwrite.io/docs/advanced/security/gdpr)
36. [Appwrite: backups](https://appwrite.io/docs/advanced/security/backups)
37. [GDPR, Art. 8](https://eur-lex.europa.eu/legal-content/EN/TXT/?uri=CELEX:32016R0679)
38. [DSA](https://eur-lex.europa.eu/legal-content/EN/TXT/?uri=CELEX:32022R2065)
