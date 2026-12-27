# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

The product is a desktop app (Windows, Linux). The HTML prototype was accepted and moved to Slint.

## Stack

- App: Rust, Slint (no WebView, software renderer), FFmpeg. This decision is settled.
- Prototype: static HTML/CSS/JS without a build step. It is for judging the look and behavior and is not distributed with the app.

## Users

The main user is a PC gamer who wants to find a fresh clip quickly after a match, trim it and send it to friends, for example on Discord. The app works in the background during the game; its window is opened briefly, between matches or after a session.

## Product Purpose

An open game clip recorder. It keeps the last minutes of play in memory and saves a clip when you press a shortcut (F8 by default). Success: as little time and as few clicks as possible between the end of the action and sending the clip to a friend.

## Positioning

Everything is free and open (GPL-3.0-or-later): no ads, payments, telemetry, watermarks or locked features. Clips are files on the user's disk, and the cloud is optional and off by default.

## Operating Context

- Recording starts when a game is detected, always, or manually.
- The library is a folder on the disk with MP4 clips and thumbnails.
- The user knows Medal.tv and expects a similar layout and similar habits.

## Capabilities and Constraints

Works today:
- replay buffer, saving a clip with a shortcut or a button, game detection;
- choice of a monitor or the game window, 10–240 FPS, resolution up to 2160p, H.264, HEVC and AV1, hardware encoders;
- separate audio tracks for the game, the voice chat (Discord and other programs from the list) and the microphone, sound per application;
- library: filters, search, albums, favorites, drafts, trash, video import;
- player and editor in the app (trimming, crop, texts, filters, volume of tracks and their parts);
- long recording next to clips, screenshots, a space limit with clean-up on request;
- microphone noise reduction and an in-game overlay (Windows);
- copying the finished file to the clipboard;
- upload to Google Drive and a link to the file, in an optional build.

Designed, not implemented:
- the whole community part: accounts, feed, profiles, friends, comments, publishing, public links. Accounts, friends and the “in game” status are built, on a local test server; the rest is a design for the future ([docs/server.md](docs/server.md)).

Undecided: who looks into the Appwrite console every week and who is the contact for reports ([docs/server.md](docs/server.md#decisions)).

## Brand Commitments

- Name: MedalCraft. Interface language: English by default, with translations (22 languages in total).
- Fixed design requirements: layout and feel very similar to Medal.tv; dark theme, background #0F0F12, cards #18181D, accent violet/indigo #6D28D9 or neon yellow/orange, corners 8–12 px, a clean sans-serif such as Inter.
- The logo, name and materials of Medal.tv are not used.
- No Premium elements: no “Upgrade” buttons, crowns, banners or padlocks on features.

## Evidence on Hand

There are no real users, community clips or statistics. The data in the prototype is sample data and must be labeled as such.

## Product Principles

1. The “find, trim, send” path is always the shortest.
2. The local library works fully without an account and without a network.
3. The recording state is visible from every screen.
4. The interface says plainly where a file is: on the disk or online.
5. A feature is available to everyone or it does not exist.
