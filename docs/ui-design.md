# MedalCraft interface design

Clickable prototype: [design/prototype/index.html](../design/prototype/index.html). Open the file in a browser, without a server or a build.
This document describes the layout, components and states of seven views. The design has been moved to Slint; the last section describes the current state.

The games, people, numbers and comments in the prototype are made up. From the community part, accounts (Settings → Community), friends and status work; the rest has no server yet.

## How to view it

- Empty, loading and error states: the “Sample data” button in the top bar. You can also add `?state=empty`, `?state=loading` or `?state=error` to the address, for example `#/library?state=empty`.
- Upload error: turn on “Interrupt uploads” in the same menu.
- `F8` saves a sample clip from any view.
- “Import a video” loads a real file from the disk. You can trim it in the editor.
- `*.mp4` files are ignored by Git. After a fresh clone, `python design/media-src/render.py` recreates them.

## Decisions worth knowing

| Topic | Decision |
| --- | --- |
| Sidebar | An icon rail and a context panel, as in Medal.tv. The mini profile is at the bottom of the icon rail. Online friends are only in the panel on the home page; until there is a real home page, the panel holds only clips from the disk. |
| Accent | Violet `#6D28D9`, unless the user chooses another. Red is reserved for recording and deleting and does not depend on the skin. |
| “Copy link” | A clip that is only on the disk has an “Upload and copy link” button. The upload can be cancelled, and the message says who will see the clip. |
| “Unsaved” status | Called “Not uploaded”. Every clip in the library is already saved on the disk. |
| Editing | Does not change the original on the disk. The trim, crop, texts, filter and audio mix are saved next to the clip and come back when the editor is opened again. “Save as a copy” creates a separate clip. |
| Leaving the editor | Unpublished changes go to the drafts. |
| Settings | They take effect only after saving. Leaving without saving undoes the changes and offers to save them after all. The appearance is visible at once in the whole window, but it also stays only after saving. |
| Premium | Does not exist. There are no padlocks, crowns, banners or watermarks. |

## Logo

A badge with a notch at the top that reads as the letter M, and a play triangle inside: a medal for a moment saved in a clip.

- The source is `apps/desktop/ui/logo.svg` (32 × 32 grid). `make.py` makes the rest in `assets/icon/`: `medalcraft.ico`, `medalcraft-512.png`, the symbol alone (`symbol-violet`, `-white`, `-dark`) and files for a website in `web/`.
- Colors: violet `#6D28D9`, white `#FFFFFF`, dark `#0F0F12`. The triangle is cut out, so the background shows through it.
- Clear space: at least 1/4 of the width of the mark on each side.
- Smallest size: 16 px on the tile, 20 px for the symbol alone. Up to 24 px `make.py` aligns vertical edges to pixels.
- On photos and busy backgrounds use the version on the tile. No gradients, shadows, outlines, rotation or other colors.
- Inside the program the tile takes the accent of the skin and the sign the color of texts on it (`Logo` in `widgets.slint`, with `logo-sign.svg`). The icon of the windows, the tray, the shortcuts and the messages above a game follow it; the exe file and the packages stay violet.
- The tray icon can also be the sign alone, white on a dark taskbar and dark on a light one. Then only the dot of the state has a color: red for recording, amber with an exclamation mark for a problem.

## Skins

The default look is dark. A skin is a choice of mode, palette, four colors, font, icons and a few sizes; the rest is calculated.

- **Tokens.** A view has no colors, text sizes or fonts of its own: it takes them from `T` in `theme.slint`. A test in `gui/look.rs` guards this. A text size is `13 * T.pt`, the height of a control `36 * T.u`, corners `T.r` or `T.pill(…)`.
  Exceptions: colors laid over video and thumbnails (fixed, because the picture under them does not change), colors of texts added to a clip, round shapes.
- **Colors.** The user chooses the background, panels, text and accent. The others (hover, lines, focus, dimmed text, text on the accent) are calculated by `core/src/color.rs`. For the default palettes they are chosen by hand.
  The light theme has its own values, not inverted ones: a gray shell, white cards, a darker accent for text and darker reds.
- **Contrast.** Text must have at least 4.5:1 (WCAG AA) on the background and on panels. Below that there is a warning and “Fix it”, which moves the text alone and, when that is not enough, also the background.
- **Icons.** All sets are the same Lucide: normal, line 1.25, line 2.75 and two-tone with a light fill of closed shapes (`gui/icons.rs`). They grow together with the text.
- **Font.** Inter, Atkinson Hyperlegible Next, Nunito, JetBrains Mono or any font from the system. Characters the font lacks are taken from Inter and then from system fonts, so each of the 22 languages works.
- **Game badges.** An icon that blends into the background gets a backing; in the light look light icons get it, in the dark look dark ones.
- **Outside the skin:** the card over the game is always dark, because it lies on any picture and must be readable, and the menu of the icon next to the clock is drawn by the system. The window for repairing damaged settings always has the default look.

**A skin file** (`.medalcraft-skin`) is TOML with a name and values, at most 16 KB. An unknown key, a wrong value or a newer version means that the whole file is refused with an explanation. It contains no paths, images or code.

**Going back** from an unreadable look: `Ctrl+Shift+F12` in any view, “Restore the default look” in the menu of the icon next to the clock (when the skin is changed) and starting with `--default-look`. Saved skins stay.

## Event themes

A layer on top of the skin: a few dozen small shapes in the background, lights on the top edge and an emblem on the side bar (`ui/season.slint`). It does not change colors or layout, does not catch clicks and does not appear with the player or in the editor.

| Theme | North | South |
| --- | --- | --- |
| Winter | December 1 – February 28/29, without New Year | June 1 – August 31 |
| New Year | December 30 – January 2 | same |
| Spring | March – May | September – November, without Halloween |
| (autumn) | nothing except Halloween | nothing |
| Summer | June – August | December – February, without New Year |
| Halloween | October 24 – November 1 | same |

- The program suggests a theme once a season, at a quiet moment, with a small card in the corner. “Turn on” lasts until the end of the season. Turning on without asking is a separate option, off by default.
- The hemisphere comes from the country set in the system or, when it is unknown, from the daylight saving time shift. In countries near the equator the program suggests only New Year and Halloween; you can choose the hemisphere by hand.
- Motion is a single timer at 12.5 frames per second. It does not exist when motion is turned off in the program or animations in Windows; when a game, a recording (including the buffer in “Always” mode), playback or editing is in progress; or when the window is hidden, minimized or not on top.
- A new theme: an entry in `Event` (`core/src/season.rs`) with dates, a shape in `ui/season/`, a branch in `Motes` and `Emblem`, colors in `SeasonTones` and a name in `gui/look.rs`.

## Shell

```text
┌──────┬────────────────────────────────────────────────────────────────┐
│ logo │ ← →  ● Recording: game ▾  [F8 Save 15 s]  Long       🔍  Demo 🔔│ 56
├──────┼────────────┬───────────────────────────────────────────────────┤
│ Home │ View       │ View content                                      │
│ Libr.│ panel      │                                                   │
│ Edit.│            │                                                   │
│ Frien│            │                                                   │
│      │            │                                                   │
│      │            │                                                   │
│      │            │                                                   │
│ new  │            │                                                   │
│ sett.│            │                                                   │
│ profile           │                                                   │
└──────┴────────────┴───────────────────────────────────────────────────┘
  72        272        rest
```

**Components:** recording state with a menu (stop, game, settings), a clip button with a line that shows how full the buffer is, a list of screens to record at once, a counter of the long recording that opens the recording menu, search for clips, people and games (`Ctrl+K`), notifications, a save notification with the “Trim” and “Copy link” actions.

**States:** recording, waiting for a game (clip button disabled), buffer filling up, saved. Below 1100 px the panel hides behind a button. Smallest window: 960×620.

## 1. Home

```text
Panel: Friends online │ [For you] Following  Popular now  Your games
       (o) nick, game │ [All][game][game][game]…
       New on computer│ ┌─────────┐ ┌─────────┐ ┌─────────┐ ┌─────────┐
       ▭ clip     🔗  │ │ 16:9    │ │         │ │         │ │         │
       ▭ clip     🔗  │ │(o) title│ │         │ │         │ │         │
       [Library]      │ │♥ 💬 ↗ 🔖│ │         │ │         │ │         │
```

**Components:** tabs, game tiles, clip card (hover preview with a progress bar, duration, title, game, avatar and nickname, date, like, comments, sharing, save for later).

**States:**
- Empty: “Start with a few friends” with search and popular clips.
- Empty after filtering: the name of the game and a way back to all.
- Loading: card skeletons.
- Error: the server does not respond, while recording and the library keep working.

## 2. Library

```text
Panel: All         13 │ Game▾ Date▾ Status▾       13 clips  Newest▾ [▦|☰] 🔍
       Screenshots  3 │ ○ Today  game            ○ Yesterday  game
       Drafts       2 │ ┌─────────┐ ┌─────────┐  ┌─────────┐
       Trash          │ │○      ☆ │ │         │  │         │
       Collections    │ │     0:18│ │         │  │         │
       Favorites …    │ │ title ✎ ⋮ │         │  │         │
       [Import]       │ │ disk MB fps time    │  │         │
       Disk ▬▬──      │ │ Copy link      ✂ ☁ │  │         │
```

**Components:** collections and albums, filters, sorting, grid and list, search, a day and game heading above the first card of a group, selecting one by one and by group, a bulk action bar (upload, move, delete), renaming in place, card menu, disk bar, trash with restoring.

**States:**
- Empty: names the shortcut and offers saving or importing.
- Empty after filtering: “Clear the filters”. The trash and albums also have their own texts.
- Loading: skeletons.
- Error: the folder does not respond, with a link to the storage settings.
- Card: rest, hover, selected, uploading with progress and cancelling, upload error with a retry, uploaded, just saved.
- Deleting: to the trash with “Undo”. Permanent deletion needs confirmation.

## 3. Editor

```text
┌ ‹ title                        ↶ ↷  [Save as a copy]    [Copy link]   ┐
│Trim    │ options     │                         │ Publishing           │
│Crop    │ of the tool │      16:9 preview       │ title, tags          │
│Text    │             │                         │ who can see it       │
│Filters │             │  0:00.0  ◁ ▶ ▷   🔊 ⛶  │ [Publish]            │
├────────┴─────────────┴─────────────────────────┴──────────────────────┤
│ [Start here] [End here]  range                                  – +   │
│ Video          ▐▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▌                                │
│ Text           ▐   [caption]         ▌                                │
│ 🔊 Game ─●──   ▐▂▃▅▃▂▃▅▃▂▃▅▃▂▃▅▃▂▃▅▃▌                                │
│ 🎤 Mic  ──●─   ▐  ▃▅▃    ▂▅▃     ▃▅ ▌                                │
└───────────────────────────────────────────────────────────────────────┘
```

**Components:** player with single-frame steps, trim handles, playhead, frame thumbnails, a bar for each audio track (game, voice chat, microphone) with volume, mute, “only this track” and parts with another volume, timeline zoom (`Ctrl` + wheel), 16:9, 9:16, 1:1 and 4:5 crop that can be moved, texts dragged on the picture and on the timeline, filters with adjustments, change history, clip visibility, estimated size.

**States:**
- No clip chosen: a list of recent clips and import.
- Empty: names the shortcut.
- Error: the file is damaged or moved, the original is unchanged.
- Publishing: progress in the button, can be cancelled, then a move to the clip.
- Low or narrow window: clip visibility is a list just above “Publish”.
- Keys: `Space`, `←` `→`, `I`, `O`, `B` for a marker, `Ctrl+Z`, `Ctrl+Y`, `Delete` for text. The handles also work with the arrow keys.

## 4. Clip

```text
┌──────────────────────────────────────┐ Comments 3
│                                      │ (o) [write a comment       ]
│              player                  │     [Insert @0:14]    [Send]
│  ▬▬▬●──◆────◆──── (◆ comments)       │ (o) nick  @0:06 text
└──────────────────────────────────────┘
 Title                 ♥  [Share] [Embed] ⋮        Similar clips
 views, date, quality                             ▭ title, author
 (o) author                       [Follow]        ▭ title, author
 description, game, #tags
```

**Components:** player (quality, speed 0.25–2×, loop, MP4 download, full screen), comment marks on the bar, clickable time in a comment, sharing, embed code, reporting in the menu.

**States:** clip only on the disk (an invitation to upload instead of comments), no comments, clip deleted, loading, connection error, file playback error.

## 5. Profile

```text
┌─────────────────────── banner ────────────────────────┐
└(o)────────────────────────────────────────────────────┘
     Nickname                             [Edit profile]
     Playing …                        or  [Follow] [Add]
     bio
     clips  followers  following  views
 [All clips] Pinned  Albums  Games
 clip cards
```

**Components:** banner, avatar with status, statistics, tabs, album with a cover made of three clips, game tiles, editing the nickname, description and banner.

**States:** your own and someone else's profile, a friend (you can write to them), invitation sent, no clips, nothing pinned, no albums, loading, error.

## 6. Friends

```text
[All 6] Online 4  Pending invitations 2  Search          │ Activity
(o) nick, game      ▭ last clip        [Message] ⋮       │ (o) likes a clip ▭
(o) nick, game      ▭ last clip        [Message] ⋮       │ (o) comments     ▭
```

**Components:** tabs with counters, a friend row with the last clip, message, game invitation, received and sent invitations, search, an activity list that can be marked as read.

**States:** no friends, no invitations, no results, loading, error. Removing a friend can be undone. Notification texts are in the present tense (“likes”, “comments”), so in languages with gendered past forms they do not assume a gender.

## What's new

A page from the side bar, just above Settings. Each version is a card: number, an “Installed” badge, date and the groups Added, Changed, Fixed. There are no empty groups.

- The newest version is expanded and, after an update, also all that arrived since you last read the page. The heading expands the others.
- The arrow at an item leads to the right settings page. The arrow keys, Page Up, Page Down, Home and End scroll the text.
- After an update the icon on the bar has a dot until someone opens the page. Nothing else happens: no windows, notifications or stolen focus. A new installation, going back to an older version and a damaged record give no dot.
- In a low window with large text the icons of the bar are smaller, and the theme emblem disappears when it does not fit.

Where the texts come from and how to add a change: [development.md](development.md#list-of-changes).

## 7. Settings

```text
Panel: Recording      │ Recording
       Audio          │ Mode                 [While a game runs|Always|Manually]
       Shortcuts      │ Resolution           [720p|1080p|1440p|4K]
       Storage        │ Frames per second    [30|60|120]
       Appearance     │ Codec                [H.264|HEVC|AV1]
       Account        │ …
       Google Drive   │ ┌ You have unsaved changes  [Undo]   [Save]   ┐
       Report         │ └─────────────────────────────────────────────┘
```

**Components:** segmented switch, list, slider with a value, toggle, a shortcut field that listens for keys, microphone test, choosing the overlay position on a screen preview, save bar.

**States:** changes unsaved, saved, listening for a shortcut, shortcut conflict, no shortcut, damaged configuration file. Under the shortcuts you see how much memory the last moments will take; yellow text warns that it is a lot for this computer. A length that does not fit is explained there at once and cannot be saved.

**Shortcuts:** a card with a row for each action: the key field, the length (clips only), “Tap” or “Long press” and a menu for clearing or removing. “Add a shortcut” adds another row for the same action.

Google Drive and Diagnostics were not in the brief. They stayed because the app has these features today; Diagnostics is a part of “Report a problem”.

**One place for each choice.** A setting has one control in the settings window. Only the quick settings over the game repeat some of them, because they are for changes without leaving the game.

## State in the app

| Element | State |
| --- | --- |
| Shell, library, settings | Works: `apps/desktop/ui` |
| Trash, albums, favorites, drafts, import | Works |
| Player | Works: frames from FFmpeg in `slint::Image`, sound through cpal |
| Editor | Works: trimming, crop, texts, filters, volume, saving a new clip |
| Markers | Works: a button next to the counter of the long recording and a shortcut, flags on the timeline of the player and the editor, “Clip from the marker”, “Around the marker” |
| Game events | Works: Settings → Games, one card with a switch for each game and buttons for clips saved by themselves. What the game marked has smaller flags: a dot for a kill, a goal or a save, a ring for a death, a line for the end of a round or a match |
| Speed | Works: editor → Trim, 0.25× to 2× for the whole clip; the timeline shows the time of the original, and the text next to it the length after the change |
| Frame from a clip | Works: the camera icon in the player and the editor, the S key; the PNG file goes to “Screenshots” |
| GIF | Works: the “GIF” button in the player and the editor, the G key; 3, 5 or 10 s from the playhead, a limit of 10, 20, 25, 50 MB or your own, the file goes to the clipboard |
| Second screen | Works: Settings → Second screen (monitor tiles with a preview, a list of open programs, drawing a part on the screen, a choice for each game). The card says “Two screens”, and the player and the editor have a switch at the top (the V key). The main button copies both files on a card, and the visible one in the player and the editor; the rest is in the menu |
| Friends in the film | Works: the Discord window is chosen in Settings → Second screen like any other program. “One film with both screens” has the layouts in the corner, side by side, one above the other and 9:16; in the corner the friends are dragged and resized on a small stage. “Copy one film” in the menu uses the chosen layout |
| Over the clips | Works: Settings → Recording → “Over the clips”: camera, own picture, text; dragging, handles, arrow keys and six ready places on a small stage. In the editor, under “Text”, each layer of a clip can be hidden, moved and resized |
| Size limit | Works: no limit, 10, 20, 25, 50 MB or your own number from 1 to 4000. “Copy” asks at once (the arrow keys change, Enter confirms the last choice) and can remember the answer; “Copy with a limit” in the card menu, next to a clip and in the editor always asks and changes the size only this time. Clip too long: an explanation and “Trim the clip”. The same choice is in the “New clip” and “Copy as a GIF” windows (a GIF always has a limit) |
| Making new clips smaller | Works: Settings → Storage, off by default. The card and the list show “Waiting to shrink” or “Shrinking 45%”, and the cross next to it keeps the full size; in the player a button does it |
| Clip link | Through Google Drive, when the user asks for it |
| Appearance | Works: Settings → Appearance, saved skins, event themes and a suggestion once a season |
| What's new | Works: an item on the side bar above Settings, with a dot after an update |
| Tray | Works: an icon with the state (recording, waiting, error) and a menu. Closing the window hides it there or quits the program. Starting with the system goes straight to the tray |
| Save sound | Works: Settings → App; a sound after saving and another after an error, with a volume; a notification when the window is hidden |
| Long recording | Works: the recording menu, a counter on the top bar that opens it, its own shortcut, the “Long recordings” filter |
| Screen recording | Works: the monitor button on the top bar and a submenu in the tray. “Record the screen” (separately for each monitor), “Record a part of the screen” and the last part once more; the recording starts at once, also without a game, and the recording menu or the shortcut ends it. A permanent source: Settings → Recording → Picture source |
| Screenshots | Works: a shortcut, the recording and tray menus, the “Screenshots” view, a preview, “Copy picture” |
| Account | Settings → Community: sign-in, invitation, nickname, picture, export and deletion |
| Friends | Works with a community server: invitations by nickname, a list, blocking, status and the name of the game (off by default). No messages, activity or last clip |
| Report a problem | Works: Settings → Report a problem, a button in an error message and one suggestion after a crash. Description, list of files, preview of the whole content, “Save ZIP…” with a choice of place, “Show in folder”, “Copy” |
| Saving in the editor | Works: one button with a choice of “Save as a new clip” or “Overwrite the original”, which is remembered. A question before overwriting (can be turned off), the old version in the trash |
| Clip length | Works: Settings → Shortcuts, next to the keys: ready lengths or your own. The memory follows the longest of them |
| Home, profile | A preview with sample data; needs a separate server |
| Game icons | Works: the icon and name of the game in the filter, on cards and the list, next to a clip, in the recording bar, in Settings → Games, Second screen and Storage and next to the game sound. Without an icon there is a tile with a letter; a clip without a game has a monitor symbol |
| Disk limit and clean-up | Works: Settings → Storage, by default without a limit and without deleting |
| Disk space | Works: Settings → Storage. Clips, long recordings, screenshots, trash and work files on one bar, free space and how much recording time it is enough for, the 5 largest files and 5 games |
| Failed clip save | A message with the reason and “Try again” (for 10 minutes); when the window is hidden, it waits for its return |
| Clip folder missing | The library says that the folder is unavailable, and comes back by itself together with it |
| Smooth motion, Keep HDR | Works: Settings → Recording; off by default, shown only where they are possible |
| Mono microphone, Limit loud moments | Works: Settings → Audio; off by default |
| Noise reduction | Works: Settings → Audio, with a microphone test; off by default |
| Overlay | Works on Windows: Settings → App; a card with the logo or a thumbnail, the name of the game and the shortcut, for 3 s (game detection 6 s), outside the recording |
| Audio tracks | Works: Settings → Audio → Voice chat (“Separate”, “With the game”, “Off”) and “Voice chat programs”; bars and the “Audio” tool in the editor. “Copy file” and uploading give one track with what you hear in the editor; “Save as a new clip” asks about the tracks |
| Sound of programs | Works on Windows 11 and an up-to-date Windows 10: a short list with icons (game, voice chat, browser #1, music, microphone, other) and “Show every program” in the editor and the player. The bar of a group sets all its programs at once. A clip with a link changes only in the editor. Settings → Audio: separate, together, off |
| Game list | Works: Settings → Games, changes at once; “This is not a game” next to the running one; the reason for the detection next to each game |
| “Is this a game?” question | Works: a card in the window, a short note on the overlay or a notification, a list in Settings → Games |
| First run | Works: folder, shortcut, microphone, encoder and a test clip; every step can be skipped |
| FFmpeg missing | Works: a full screen with “Choose a file”, “Check again” and “Without recording for now”; your own file also in Settings → Report a problem |
