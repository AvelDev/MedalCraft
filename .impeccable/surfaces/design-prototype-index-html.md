---
version: 1
slug: "design-prototype-index-html"
primary_target: "design/prototype/index.html"
related_targets: []
---

# MedalCraft app prototype (7 views)

Mode: Operate. Audience: a gamer who wants to find a clip between matches, trim it and send it to friends. Community data is sample data and is labeled as such in the interface. The HTML prototype comes before the move to Slint.

## Direction contract

THESIS: The “find, trim, send” path should be shorter than in Medal.tv. The layout deliberately follows the pattern of the category (icon rail, context panel, dense clip grid), because the brief asked for it. Rejected: everything that sells, meaning banners, recaps, crowns and padlocks.

OWN-WORLD: Background #0F0F12, shell #131317, cards #18181D, outlines #26262D. Violet #6D28D9 only for the main action, the selection and the trim range; the lighter #A78BFA for text and focus. Red only for recording and deleting. Inter, corners 8 and 12 px, Lucide icons. The clips themselves bring the color.

STORY: The user sees that the game is being recorded, finds a fresh clip by day and game, copies the link from the card or opens the editor. They always know whether the file is on the disk or online.

FIRST VIEWPORT: A 56 px title bar with the recording state and the F8 button on the left. A 72 px icon rail with avatars of online friends and a mini profile at the bottom. A 272 px library panel with collections and disk space. The rest is the filter bar and the 16:9 grid; day headings stand above the first card of a group. The main action of a card, “Copy link”, is in the footer of every card.

FORM: The pattern was given in the brief. Signature: F8 works everywhere, and a saved clip drops into the library with the “Trim” and “Copy link” buttons. seed: none (pinned), “extremely similar to medaltv”, “background #0F0F12, cards #18181D, violet/indigo accents #6D28D9”, “design the 7 views below in detail”.

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance

## Undecided

- Where the clip link comes from without a community server (Google Drive or a future server).
- Player and editor in Slint: how to decode video.
