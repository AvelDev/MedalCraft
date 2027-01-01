# Architecture and runtime contracts

## Data flow

```mermaid
flowchart LR
    D[GameDetector] --> E[Engine]
    UI[Slint] --> E
    E --> V[VideoCapturer]
    E --> A[AudioCapturer]
    V --> H[GPU surface → hardware encoder]
    A --> W[Audio worker / resample / encode]
    H --> R[Encoded GOP replay ring]
    W --> R
    H --> L[Live mixer → a client for each service]
    W --> L
    R --> M[Mux worker → local clip]
    M --> Q[Durable upload queue]
    Q --> C[CloudUploader / Google Drive]
```

The engine is the only owner of the session lifecycle. State machine:
Idle → AwaitingPermission → Capturing → Saving → Capturing → Stopping → Idle.
Saving means a snapshot in the background; capture goes on. Errors lead to Faulted,
and cancelling ends the tasks and releases resources on the threads that own them.
When only the picture source ends (the game changes its screen mode, the window disappears), the engine resumes it
without losing the buffer or the sound; a different picture format starts the buffer anew. The detector provides the game window
together with its size, which decides the shape of the picture. A new size during a long recording waits until the recording ends, because a file has one format. The window is reported
even if it appears later than the process.

## Ownership and performance

COM objects, PipeWire contexts, DMA-BUF/D3D11 surfaces and fences are private
to the adapter. The public video port combines capture and encoder: surfaces do not have to
pass through the API of a generic CPU buffer. GPU import is a goal, not a promise:
the format, driver or encoder may require a conversion or copy. We do not force Send on
native handles; Send applies to the facade with a command channel.

Channels must have a finite capacity. Callbacks use preallocated slots and
try_send, without blocking, disk operations or HTTP. When the video queue
is full: drop before the encoder, or reset to the next keyframe;
random reference packets must not be removed after encoding. Audio reports
a discontinuity, and the worker fills it according to the clock. The control worker collects counters of
lost frames, latency, queue lengths and the estimated cost of copies.

Replay stores compressed GOPs and the related audio packets within limits
of time and bytes. A save starts at a keyframe, keeps the codec extradata
and correct PTS/DTS, rebases timestamps to the new container and aligns the audio.
It reaches back as far as the longer of two values: `clips.clip_seconds` and `replay.duration_seconds` (`Settings::reach_seconds`). The desktop program has no control for the second one, so it uses 0 there and the first one or the longest shortcut decides (`Settings::drop_retired`). A longer clip
therefore extends the buffer by itself, and a shorter one does not change what someone chose deliberately. The byte limit is calculated in `core/src/memory.rs`: the video bitrate
times 1.5 (as much as the encoder may produce for a difficult picture), all audio tracks and the parts between keyframes, separately for both pictures, together at most 1/3
of the computer's memory. When the clip needs more, a small part (1/16 of the memory, 256 MiB–2 GiB) stays in memory and the older GOPs go to disk (`capture/src/spill.rs`):
segments of 64 MiB in `.medalcraft/buffer` of the clip folder, written by their own thread and never moved. The system deletes them when they are closed, also after a crash; what is left anyway goes away at the next start.
The room for them (`storage::room`) is half of the free space above the low-space limit, and never more than what is left of `storage.limit_gb`. A disk that fails or is too slow only shortens the buffer. The default `max_bytes` means "choose automatically"; any other value is a hard limit from the file (at most half of the memory).
Changing the length while recording only moves the limits (`Engine::fit_buffers`): the encoder keeps running, and what is already in the buffer stays.
The buffer of the second picture does not shrink while any clip is waiting for sound. `EngineEvent::ClipSaved` says in `short` that less was in memory than requested.
A snapshot pins segments; the limit includes pinned data. When there is no budget left,
the save should be refused or the number of parallel snapshots limited. The muxer writes
a temporary file next to the target (`.name.partial`), flushes it to disk and only then renames it.
The library hands out names; a name promised to one clip never goes to another, even when the file does not exist yet.
FFmpeg that hangs while saving a clip (4 min) or editing (10 min without a sign of life) is terminated.

A track that starts later than the picture gets silence at the beginning (`mux::late_starts`), because FFmpeg rejects a file with a track
that it does not find at the start. A long recording waits up to 10 s for all tracks; when sound arrives later, it starts one new file.

Sound leaves the encoder later than the picture. A clip and a recording that is ending therefore wait for the sound up to the end of their
picture, at most 10 s (`saving.rs`). The engine keeps a clip that could not be saved in memory for 10 minutes:
`Command::RetryClip` saves it again.
`EngineEvent::SaveStarted` is sent right after the clip is cut from the buffer, before the file exists: this is when the player hears the signal and sees the card.
An empty buffer and a lack of space are checked earlier and give `SaveFailed` at once; the same request during a save gives `SaveBusy`.
`ClipSaved` no longer announces anything, and when the file fails, `SaveUndone` and `SaveFailed` arrive.
One action can have many hotkeys (`[[hotkeys.more]]`), and a clip hotkey can have its own length; memory reaches back as far as the longest of them (`Settings::reach_seconds`).
The same keys can do one thing on a tap and another on a long press: `Settings::chords` combines them into one `Chord`, so the adapter registers every combination once
and reports only its position on the list. A tap waits for the key to be released only when a long press does something else. `core/src/hold.rs` measures the time, and a separate task (`engine/src/hold.rs`) watches it, because the engine can be busy.
Adapters report only that a key was pressed and released; RegisterHotKey does not report the release, so on Windows the key state is polled while the key is down.
When the key state is not visible in front of a game with administrator rights, a hotkey with two actions acts as tapped, and a hotkey with only a long press as held.
The Wayland portal gets a separate name for every combination (`save-clip`, `save-clip-120s`), so that the desktop remembers its keys.
An audio encoder that died comes back after 5 s, and the gap after the computer
sleeps is not filled with silence. A recording with a gap longer than a minute is split into two files.

A long recording takes the same encoded packets as the buffer, so a second encoder is not needed. The writing
thread builds MPEG-TS from them and passes it to an FFmpeg process, which writes fragmented MP4 in
`.medalcraft/recordings`. An interrupted file can be played, and at the end FFmpeg converts it in place to a regular
MP4 (`hybrid_fragmented`, FFmpeg ≥ 7.1; an older one leaves the fragments). The engine never waits for the disk: when
the packet queue fills up, the recording skips the picture until the next keyframe. A recording lives longer than
the capture session. A gap shows as a still picture and silence, and a different picture format starts the next file.
It is ended by the user, the end of the game, less than 1 GB of free space or a minute without a picture. After the
program is killed, the next start repairs the files and adds them to the library.

The second picture (`engine/src/second.rs`) has its own FFmpeg process, its own buffer with a separate memory limit and its own errors; none of them stops the recording of the game.
When nothing is selected, neither the process nor the buffer is created. Both processes take frame times from one monotonic system clock at the moment of capture
(`VideoConfig::paired`), so they do not need to be synchronized later. The source is `gfxcapture`, which gives a frame only after the picture changes: the encoder of the second stream
does not wait for the next ones, and the file has a variable frame rate and a mark in `handler_name`, which tells the preview, the editor and the render to hold the last frame (`edit::held_filter`).
A save (`second::fit`) stretches the picture exactly to the bounds of the game clip. A second picture that started later stands still at the beginning; in a long recording its file starts later, and `Pair::offset_ms` holds the difference.

**Windows 10 and the yellow border.** Before build 20348, Windows Graphics Capture draws a border around the recorded screen that cannot be turned off (`IsBorderRequired`; from 20348 on `gfxcapture` turns it off itself).
A monitor and its region are therefore captured there by `ddagrab` (Desktop Duplication), also for screenshots and previews. `displays::duplicated` finds the monitor by its handle, because the DXGI number (card and output) is not the number from the list of monitors.
Without scaling the picture stays on the card. Scaling, a rotated monitor and a monitor of another card go through memory (`hwdownload`), because `scale_d3d11` does not work on every card. When `ddagrab` does not start, `gfxcapture` with the border remains.
A game or program window is still captured by `gfxcapture`, with the border: Desktop Duplication knows only the whole monitor, so after Alt+Tab it would record other programs.

**Size of the picture.** 720p, 1080p, 1440p and 4K tell the height (`video::picture_size`), so 3440×1440 at 1080p gives 2580×1080. The width ends at 4096, the most that H.264 encoders take, and nothing is enlarged.
A size written by hand that is not 16:9 stays a limit of both sides. A window gets a picture of its own shape. When its size changes during a long recording, it is scaled into the size from the beginning (`VideoConfig::canvas`), and the source starts again after the recording ends.

Every 2 s the engine checks monitors and windows through `Screens`. A monitor is remembered by its model and connector, not by its number. A closed or minimized program window, a disconnected monitor, a region outside the screen
and a game on the same screen give the `NoSecond` state and one message; something else is never recorded instead. On Wayland the second picture has its own consent in the portal (`linux/second.rs`).

In the library a pair is two files with the same `Pair::id` in the metadata. `library::join_pairs` joins them into one record (`ClipRecord::second`), and trash, restore, name, favorites, albums and the space limit act on both.
Edits and drafts belong to the files. When one file is missing, the other is a regular clip. `capture/src/edit/compose.rs` makes a video of two pictures from the saved edits of both.

The layout of that film and the corner and size of the small picture are settings (`second.film`); `compose::sketch` gives the same arrangement to the small stage in the settings.

**Camera, own picture and text over a clip** (`core/src/layers.rs`). The camera is recorded like the second picture (`engine/src/camera.rs` uses `second::Second`): its own FFmpeg, buffer and errors, and times from the common clock.
It is not a second card in the library. A save writes the camera of that interval as a film into `.medalcraft/layers`, and the edit of the clip gets a layer with the name of the film, how much later it begins (`Film::offset_ms`) and its place.
`edit::video_filters` draws the layers with `movie=` and `overlay`, so the player, thumbnails, copies, GIFs and one film of two pictures show the same, and the place can be changed or the layer hidden afterwards. The file of the clip itself keeps the plain picture.
An own picture is a layer too, kept once under the hash of its contents. The text from the settings is an ordinary text of the editor in the first edit of the clip.
"Edited" in the library means more than these (`ClipEdit::has_only_layers`), and "make new clips smaller" still works on them. The files of layers are deleted with the last clip that names them, also one in the trash.
A screenshot gets the layers burned in at once.

Why not burn the camera into the recording: 1080p60 of a game with a 720p30 camera on a computer with NVENC, processor time of all FFmpeg processes, in percent of one core:

| Way | Processor |
|---|---|
| Only the game, all the way on the graphics card | 3–7% |
| Camera burned in (`hwdownload`, `overlay`, `hwupload`) | about 52% |
| Camera as its own film, x264 veryfast | 27–33% |
| Camera as its own film, x264 ultrafast | about 11% |
| Camera as its own film, `h264_nvenc` | about 8%, of which 3% is the source |

Burning in takes every frame of the game off the card. A film of its own does not touch the game, costs the least with a hardware encoder and can still be moved. When the card has no free session, the processor encodes the camera.
These numbers come from synthetic sources (`lavfi`); a real camera adds the cost of its driver and of decoding MJPEG.

The camera is opened only during a session and while its preview in the settings is open. Its preview is closed before a recording needs it. A missing or busy camera gives `NoCamera` and one message, and the engine tries again every 2 to 10 s; an open one without a picture for 10 s is restarted.
An interval in which the camera was away gives two films with a gap. A long recording gets films of its own (`Engine::film`) through the same `StreamRecorder`; the note for a crash names them, and the repair fixes them too.
Cameras come from DirectShow or Video4Linux through FFmpeg (`capture/src/camera.rs`). Their names never go to the logs. With the test picture as the source of the game, a pattern replaces the camera.

Recording only the screen (`engine/src/only_screen.rs`, `Command::RecordScreen`) is a regular long recording with a different source: a monitor or its region.
For that time the session starts anew with this source, the buffer starts from zero and the second picture is stopped. The saved settings do not change.
A game that starts or ends meanwhile changes nothing; its buffer starts after the recording ends. A second recording during the first one is refused.
Clips and recordings have the fixed name `library::SCREEN` in the metadata, which the interface translates. The "game" track is then the system sound, unless it is off.
The fixed source `capture.target = "region"` works the same way, except that `detection.trigger` decides when to record, as always.

The `CaptureTarget::Monitor` source gives a frame only after the picture changes, so the file has the same mark as the second picture, and the last frame lasts until the end of the sound.
Every 2 s the engine looks for the monitor by its identity. A new resolution gives a new file, and a region is cropped to what is left, always to even sides.
Nothing replaces a disconnected monitor: the engine keeps trying and ends the recording after a minute. The position of the monitor on the desktop and the scaling do not matter, because a region is counted in the monitor's pixels.
On Wayland the screen is selected in a system window, and the `crop` filter cuts the region from the portal picture. The consent for such a recording has its own token, so it does not change the remembered choice for games.

The installer does not kill the program. Every copy holds a named session event `Local\MedalCraft-quit-<hash of the exe path>`
(`crates/platform/src/closing.rs`). `--quit` signals it and waits until the name disappears, that is, until the last process of this file ends.
The program then does the same as after "Quit": it finishes the recording and waits for clips being saved. This also works in the window about rejected settings.

FFmpeg is looked for in this order: settings, `MEDALCRAFT_FFMPEG`, the program folder and PATH. A file given in the first two
places must exist; nothing replaces it. Without FFmpeg the GUI works without the engine and shows a screen where it can be selected;
`Gui::start_engine` then starts the engine without restarting the program. On the first run the engine starts
only after the folder, hotkey and microphone are chosen (`gui/welcome.rs`).

A screenshot is made by a separate, short FFmpeg process with the same source as the recording, but in full resolution.
It therefore works without a session and does not interrupt one. The PNG appears in the game folder only as a complete file. In the library
a record has a type (clip, recording, screenshot); no type in old metadata means a clip. The library does not show foreign PNG files.

The overlay (`crates/platform/src/windows/overlay.rs`) is a separate window with its own thread. It does not enter the game process and does not take focus or clicks,
and `WDA_EXCLUDEFROMCAPTURE` excludes it from capture. GDI+ draws the card (`card.rs`) once per message; after that the window only moves and fades. `gui/overlay.rs` decides on the content from engine events, so it also works without the program window.

While a game with a protection system runs (`ProcessInfo::protected`, from the names of files in `catalog::is_protected`), the overlay window does not exist,
the quick settings do not open and only errors go to the notifications of the system. The sounds stay. `ui.above_protected` turns this off.

Quick settings over the game (`gui/panel.rs`, `ui/panel.slint`) are a regular Slint window covering the whole monitor of the game, transparent in the middle. The `hotkeys.overlay` hotkey
(off by default) opens it through the `OverlayAsked` event; the same hotkey, Esc or a click in the empty middle closes it. The window takes the keyboard and mouse, and returns focus to the game after closing.
A change takes the same path as in the settings: validation, file, `ReloadSettings`. What the system requires (a place over the game, no taskbar entry, exclusion from recordings) is done by
`crates/platform/src/panel.rs`. On Wayland, windows drawn without the graphics card are opaque, so the panel is a small, solid window there.

After the list of games changes, the engine restarts detection and passes it the known games. A game that no longer counts gives the usual `GameExited`,
so recording and a long recording end in the same way as after leaving the game.

Frame rates above 240 (up to 540) use the fastest preset of the encoder. The settings offer them only after `encoder::speed` measured that the chosen encoder reaches them at the chosen size.

Smooth motion (`capture.blend`) and monitors in HDR go through our own capture on Windows (`platform/src/windows/studio`, port `Studio`): Windows Graphics Capture gives every picture of the monitor, a shader adds them up in linear light,
each weighted by the time it was visible, and only the finished picture is read from the graphics card and given to FFmpeg as NV12 or P010. FFmpeg could mix too (`tmix`), but it would copy every picture of the source through the processor.
On X11 and for the test pattern that is what happens, with at most 4 pictures for one and 240 in a second. On Wayland there is no mixing, so the setting is hidden.
A monitor in HDR is always tone mapped to BT.709, because the 8-bit way cuts off everything brighter than its white. With `capture.hdr`, NVENC and HEVC or AV1 it is recorded as HDR10 (P010, PQ, BT.2020);
`bitstream::with_light` writes the light and colours of the monitor into every keyframe, because the encoder does not get them from raw pictures.

`audio.microphone_mono` averages the channels before the encoder. `audio.limiter` adds `alimiter` behind the mix, so it works only with `clips.mix_audio_on_export`.

Noise reduction (`denoise.rs`, RNNoise) runs on the thread that feeds the AAC encoder, and only on the microphone track.
The latency of the network is removed before encoding, so timestamps do not change. The queue before the encoder holds 10 s of sound,
so that a short lack of processor time does not leave silence. A track without sound gets silence only a second after the last packet.

Every few seconds the engine reads the free space, and after a save and every 10 minutes it checks the limit (`storage.rs`). Automatic
cleanup is off by default. The selection of clips is a separate function without side effects, also used for the preview.

All tracks use one monotonic session timeline. Calibrating device
clocks, drift correction and resampling are the duty of the workers, not the GUI.

### Voice clips

Off by default (`[voice]`). The `VoiceListener` port is in `core/src/voice.rs`, the VOSK adapter in `crates/voice`, and the engine (`engine/src/voice.rs`)
starts it only when the feature is on and either the replay buffer is running or a microphone test is in progress in the settings. After stopping, the model leaves memory.
The `Heard` event carries the number of the phrase; the engine saves a clip of its length in the same way as after a hotkey, and saves nothing during a test.
`Settings::reach_seconds` includes the longest phrase.

- The download (`files.rs`) starts only after the feature is turned on in the window: addresses, sizes and SHA-256 are fixed in the code, the hash is checked before unpacking,
  paths outside the folder are rejected, and the finished folder appears at the end with one rename. The library is loaded from its full path.
- There are two models. The English one comes with the library, the Polish one (53 MB) separately when a phrase is not English; each is loaded only when it has a phrase of its own.
  A Polish word that is not in the model's list is assembled from known pieces ("klipuj" is "klip uj"), because Polish is read as it is written.
- Sound (`listen.rs`) is a separate stream of the selected microphone, 16 kHz mono, on a low-priority thread. A missing microphone means silent retries.
- The grammar is the phrases, `[unk]` and a few common words that catch similar-sounding sentences. A phrase counts when the partial result is stable,
  the final one confirms it with enough confidence and 2 s have passed since the previous one.
- Neither the sound nor the recognized text goes to the logs, the report or the disk. The report says only whether the feature is on and how many phrases there are.
- Windows x64 and Linux x86_64 with glibc; Flatpak has no network access, so the card says that the feature is not available.
- Trials with the real VOSK: `MEDALCRAFT_TEST_VOICE=<folder> cargo test -p medalcraft-voice -- --ignored`. Windows generates the speech straight to files.

### Live streaming

Off until somebody chooses “Go live” (`[live]`). The types and the `LiveStreamer`/`LiveStream` ports are in `core/src/live.rs`, the adapter in `capture/src/live.rs`,
the decisions in `engine/src/live.rs`, the keys in `runtime/src/live.rs`. The game is captured once: `Engine::on_packet` gives the same encoded packets to the buffer, the recordings and the stream.

- **Path.** Packets → bounded queue (4096) → one FFmpeg (the mixer) → MPEG-TS → one `Uplink` thread for each service. The mixer mixes the chosen tracks of sound into one AAC track.
  It copies the picture when it is H.264 of the same size and frame rate, with a key frame at least every 2 s and a bitrate that fits (1.5 × recording ≤ stream); otherwise it encodes it a second time with a constant bitrate.
  The second encoder tries decoding on the NVIDIA card, then another hardware decoder, then the processor.
- **Cost**, processor time for 10 s of 1080p60 with two tracks of sound: copying 0.42 s (4 % of one core); 720p60 from NVDEC to NVENC 1.8 s (18 %); with scaling on the processor 3.4–3.7 s;
  decoding on the processor and NVENC 6.4 s; everything on the processor (x264 veryfast) 11.7 s.
- **A slow network does not reach the clips.** `push` never waits. Every uplink has its own queue of 4 s; when it is full, pictures are left out up to the next key frame and counted. One service that does not answer
  does not stop the others. Reconnecting waits 2, 4, 8, 15 and 30 s.
- **Keys** are only in the keyring of the system (`live-twitch` and so on; feature `keyring` of `medalcraft-cloud`, without the cloud). FFmpeg shows its whole address in the list of processes, so RTMP and RTMPS are sent by
  our own client (`capture/src/rtmp.rs`, rustls); a key repeated by a server is removed from its message. SRT goes through FFmpeg, so it takes no key and no password, only a `streamid`. An address with a password is refused, because the settings are a plain file.
- **What nobody expects to be seen stays out.** With the game window as the source, a picture of the desktop never goes out: the stream waits for the game and ends after 10 minutes without it. Nothing from the buffer before the start goes out either.
  The voice chat, music and browsers are off by default. A sound can be turned off during a stream; the other settings work from the next one.
- `picture()` in `capture/src/live.rs` builds the picture of the stream and is the place for a second screen or a camera later.
- RTMP needs a picture all the time, but a monitor or a part of it gives none while nothing changes. A service may then end the stream.

Recommendations of the services (H.264, AAC, constant bitrate, a key frame every 2 s): Twitch [ingest](https://dev.twitch.tv/docs/video-broadcast/) and [servers](https://ingest.twitch.tv/ingests),
YouTube [settings](https://support.google.com/youtube/answer/2853702?hl=en) and [RTMPS](https://developers.google.com/youtube/v3/live/guides/rtmps-ingestion?hl=en),
Kick [help](https://help.kick.com/en/articles/7066931-how-to-stream-on-kick-com). Limits of 6 Mbit/s (Twitch) and 8 Mbit/s (Kick) only give a hint in the window.
Tests use an FFmpeg listener on 127.0.0.1 and never a real service.

### Game events

Off by default (`[events]`, a switch for each game). The `GameEvents` port and the names of clips are in `core/src/events.rs`, the adapter in `crates/events`,
the logic in `engine/src/events.rs`. Only interfaces opened by the makers of the games are used: no memory reading, no injected code, no reading of the screen.
A game is listened to only while it runs and something is recorded. Everything stays on 127.0.0.1; names of players, the token and addresses do not go to the logs or the report.

| Game | Interface | What the player has to do |
| --- | --- | --- |
| Counter-Strike 2 | Game State Integration: the game posts its state to us | start the game again |
| Dota 2 | the same | the launch option `-gamestateintegration` and a new start |
| League of Legends, Teamfight Tactics | Live Client Data API, `https://127.0.0.1:2999` | nothing |
| Rocket League | Stats API, TCP 49123 | `PacketSendRate` in `DefaultStatsAPI.ini` and a new start |
| osu! | none of its own: tosu or gosumemory, `http://127.0.0.1:24050` | run one of them |

- **Files in games** (`files.rs`): `gamestate_integration_medalcraft.cfg` is written after the game is turned on, removed after it is turned off and on uninstall (`runtime::forget`).
  The folder comes from the Steam library (`Stores::steam_folders`). The address, a random token of 256 bits and the list of written files are in `events.json` next to the upload queue;
  the list is saved first, so that no file is left behind.
- **The listener** (`gsi.rs`) is bound to 127.0.0.1 and takes only `POST` with the right token, our own `Host`, no `Origin` and a body of at most 512 KB, from at most 8 connections.
- **Riot's certificate**: the client for League trusts only the root from `riotgames.pem` and speaks only to 127.0.0.1, without a proxy and without redirects.
- **Only the player**: Counter-Strike compares the shown player with the owner of the game and ignores states with `allplayers` (sent only to spectators and in replays); in Dota 2 a spectator gets teams instead of a player;
  League gives a spectator no active player; in Rocket League whoever sees the boost of both teams is watching; osu! results need the name of the signed-in player and a map played a moment before.
- Each game sends differences to a channel with `try_send`; a full one loses the event, never a frame. The engine keeps the last 2000 events in memory.
- **Names**: the best row of kills in the clip ("3 kills on Mirage"), not their sum. A row is one life in one round, or one fight. The name goes to the metadata, the file keeps the game and the date.
  It is given once, when the clip is written, so it never replaces what the user typed. Long recordings keep their names.
- **Markers** have a kind in `mark_kinds`, next to `marks`; missing kinds are markers of the player, and files without them look as before.
- **Clips saved by themselves**: the engine waits 5 s after a chosen event, longer when something more happens, and saves from 10 s before the first kill of the row, 20 s to 2 min in total.
  They stop at `daily_limit` in 24 hours, below 3 GB of free space and above the space limit of the user. `ClipRecord::automatic` counts them after a restart too.
- Not used: War Thunder (its local page describes everybody and does not say who the player is) and Minecraft (its log is a translated text, not an interface).

## Systems and detection

| Area | Linux | Windows |
| --- | --- | --- |
| Video | Wayland: ScreenCast portal + PipeWire (copy through the CPU, raw frames on FFmpeg's stdin); X11: `x11grab` | WGC/D3D11; DXGI as a later fallback |
| Windows and the active window | X11: EWMH, PID from XRes; KDE Wayland: a script in KWin (`linux/kwin.rs`); other desktops: none | Win32 foreground/window events |
| Application audio | connections only with the PipeWire nodes of this game; none without PipeWire | process loopback and the PID tree, each program separately; Windows 10 from build 19041 after a trial, from 20348 always |
| Global hotkeys | X11: XGrabKey; Wayland: GlobalShortcuts portal, with commands through the single-instance socket as a backup | RegisterHotKey |
| GPU | NVENC / VAAPI / QSV depending on the driver | NVENC / AMF / QSV depending on the driver |

Wayland gives no universal, silent choice of any window and no global
observation of focus. The portal may require the user to choose; the restore token is
treated as sensitive and updated according to the portal version. We support
runtime negotiation of versions and stream identifiers: the serial when available,
otherwise the node ID within the active session. The process monitor works
independently of the limited observation of windows; the user can select the game by hand.

The detector combines the process tree, the metadata of the executable file, Steam information,
the Wine prefix and Proton. A launcher is not automatically a game. The identity is PID + start
time, because a PID can be reused. DirectX under Proton may mean DXVK
or VKD3D/Vulkan on the host. DLL injection, hooks and interaction with anti-cheat are
out of scope for the first version. Scanning must work with normal permissions.

**How a game is recognized.** The first matching answer wins:

1. Settings: `ignored` never, `extra_games` always. Only the file name is compared, so two different programs called `game.exe` share an answer.
2. The list of known files (`catalog.rs`), followed by the list of programs that are not games: browsers, players, editors, launchers, messengers, tools.
3. Store data on the disk (`stores.rs`), together with the real name: Steam (`appmanifest_*.acf`; the "tool" type from Steam's cache is excluded), Epic (`.item`),
   GOG (registry, `goggame-*.info`), Xbox (`MicrosoftGame.config`), EA (`installerdata.xml`), Riot, Ubisoft and Battle.net (registry), and on Linux the variables of Heroic and Lutris.
   A damaged file is skipped and the name of the library folder remains.
4. Behavior (`traces.rs`), only for programs with a window:

| Trace | Whole monitor | Graphics card (3D) | Result |
| --- | --- | --- | --- |
| engine files next to the program (Unity, Unreal, Godot and others) | yes | – | game |
| engine files next to the program | no | ≥ 2% | game |
| Windows entry (`GameConfigStore`) | yes | – | game |
| Windows entry | no | ≥ 10% for 3 readings | question |
| none | yes | ≥ 10% for 3 readings, without video decoding | question |
| Chromium, CEF or Gecko files | any | any | nothing |

`GameConfigStore` is wrong about some tools, so it is not enough on its own. A 4K60 video in full screen used about 3% of the card (RTX 4070), hence the 10% threshold.
A light game without engine traces may not exceed it; "Add a running program" remains for that case.
The card is read only for candidates: the "GPU Engine" counters on Windows, `/proc/<pid>/fdinfo` on Linux. The NVIDIA driver on Linux reports nothing there,
so engine files and full screen are what counts.

On Windows, processes are opened only with `PROCESS_QUERY_LIMITED_INFORMATION`, without reading memory or modules and without hooks. This is why `sysinfo`,
which asks for `PROCESS_VM_READ`, is not used there. A scan takes only process numbers, and details only of new ones.

On Windows a game from a store counts only once it has a window. Processes with the same game name are one game; when the launcher closes, the process with a window replaces it.
Of several games the one in front is recorded, and a long recording stays with its own. On Wayland outside KDE, windows of other programs are not visible: engine files and a loaded graphics
library make a game, and there are no questions about unknown programs.

An uncertain program sends `GameEvent::Unsure`. The engine does not record it and announces `GameUnsure` once; the question goes to `detection.unsure`,
and the answer to `extra_games` or `ignored`. The reason for the recognition (`Evidence`) travels with the game up to the interface.

A PipeWire node may not have a reliable PID. In that case we do not guess
the audio source and do not silently switch to recording the whole system.
On Linux `GameAudioCapturer` connects its stream to the outputs of the game. A PipeWire client has a process number verified by the server,
while a PulseAudio client only states its own, so the number is compared with `/proc` (also `NSpid` in containers) and with the program name.
The descendants of the game and programs with the same Proton/Wine folder belong to it. When something foreign matches too, the stream is not recorded.
After 15 s without a match the status gets `audio_problem`. The application does not take the sound of the whole system then.

PulseAudio may require routing to a separate sink; it does not always give equivalent
per-process isolation. The game, voice chat, microphone and mix have separate `TrackId` values.

**Voice chat.** Programs from `audio.voice_programs` have their own track (`AudioSource::Programs`), and "Whole system" leaves them out
(`AudioSource::SystemWithout`). `Sound` from `core/src/media.rs` writes and reads the track roles: the titles `Gra` (game), `Rozmowa` (voice chat) and `Mikrofon` (microphone)
in MP4 and MKV; files without these names have roles by order.

- Windows: process loopback takes one process tree per stream and either records it or leaves it out. Voice chat is one stream per program,
  summed in `windows/voice.rs`. Only one program can be left out at a time; when two are playing, the second stays in the game track, and `audio_problem` names it.
  One thread reads the list of programs for both tracks, every 0.4 s. When the program to leave out changes, a new stream takes over without a gap.
- The leave-out mode hears all output devices. A mixer that plays the sound a second time (Sonar, VoiceMeeter) can therefore cause an echo
  or let voice chat into the game track. The "With the game" setting helps then.
- Linux: `GameAudioCapturer` has a separate PipeWire stream for every track and connects it to the outputs of the right programs; any number of them can be left out here.
  Outputs of filters and loops (`node.link-group`) do not go to the game track, because they repeat the sound of others. Without PipeWire, voice chat stays in the system sound.
- When separation is not possible, the engine reports `NO_VOICE_TRACK`. A clip without voice chat does not get an empty track for it; a long recording has one, because it is not known in advance
  whether someone will speak, and the editor hides a strip that contains only silence.

**Every program separately.** The default for "Whole system", Windows from 10 2004 (build 19041): one source, `AudioSource::EveryProgram`,
then replaces the game and voice chat tracks. "Game only", "Off" and voice chat "With the game" work as above. The decisions (`platform/src/programs.rs`)
do not call the system, so tests check them on made-up programs; `windows/programs.rs` only reads sessions and processes and opens streams.

- What is playing: audio sessions every 0.2 s, the process list every 1 s or at once when an unknown number appears. A process is a PID and a start time, and a parent younger than its child does not count.
- `trees` selects trees none of which contains another, with every playing process in exactly one. A browser opened from Discord has its own tree
  as long as Discord is silent. When both are playing, Windows gives only their sum: it goes to one track, and `audio_problem` names these programs.
- The game, voice chat, music and browsers get a stream before they play. Another program may lose the beginning of its first sound, up to about 0.2 s.
- 12 tracks: 11 individual ones and one shared (titled `Inne`, other) for the rest and for programs set to "Together". A track belongs to a program until the end of the session,
  so after a restart the program returns to its own. System sounds (process 0) are not on any track.
- All tracks go in one packet with 24 channels (`TrackId::PROGRAMS`) to one FFmpeg process, which encodes 12 AAC streams.
  A new program therefore does not change the encoder or the buffer. The microphone keeps its own encoder. 60 s of sound on 12 tracks takes 7.8 s of processor time.
- A save leaves out tracks that were silent for the whole file, including the microphone. A long recording does this at the end.
- The title of a track in the file says what it is: `Muzyka: Spotify [Spotify.exe]` (`Muzyka` is music). It survives editing, copying and import; the same list is in the clip metadata (`slots`).
  Program names do not go to the logs or the report.
- When separation is not possible (older Windows, Linux without PipeWire), the split into game and voice chat remains, and the settings say so.

**Program icons.** `platform/src/icons.rs` takes the icon from the exe file on a separate thread and saves a PNG of up to 128 px in `.medalcraft/icons` in the library.
A clip shows it even after the program is uninstalled. Without an icon there is a symbol of the kind: a note, a browser, a conversation. Nothing is downloaded from the network.

**Game icons.** The key is the name of the game (`game_icon_key`), because this is how the game is called in clips and folders: a different path or exe version changes nothing, and two games with the same file name have two icons.
The engine saves the icon when it detects a game (`IconStore::keep_game`). The order: the store's icon (Steam, Xbox, GOG, Epic, Riot, Battle.net), the game's exe file, the small 32 px one from Steam's cache. The first with a side of 48 px or more stays for good; a smaller one gives way to a better one.
Java, Electron, Python, DOSBox and other programs that only run games (`is_runtime`) do not give their icon. Minecraft takes the grass block from the game files or the launcher.
Games from older clips are looked up once, after the first read of the library; `icons/games.json` remembers what was already looked up (only hashes of names) and which programs are which games (file name and game name, without paths).

`platform/src/pictures.rs` reads ICO, PNG, JPG and icons from PE files as untrusted data: there are limits on size, dimensions and memory, and a bad file means no icon. It works the same on Linux, so games under Wine and Proton have icons too.
The window asks for an icon through `Games.look` (`gui/games.rs`, the `GameMark` element). A separate thread reads the files, and one pixel-exact picture is shared by all cards. Without an icon there is a tile with the first letter and a fixed color; almost black icons get a light background.

**Audio editing.** `part_gain` in `core/src/edit.rs` calculates the volume of parts with a 20 ms transition. The preview (`gui/player.rs`, `limiter.rs`) and the export
(`capture/src/edit.rs`) use the same formula and limiter; the test `the_preview_sounds_like_the_finished_file` compares the result.
Microsoft promises process loopback from build 20348, but Windows 10 from 2004 (19041) with updates has it too. There `wasapi.rs`
briefly opens both kinds of streams once, and only the result says whether the sound of programs can be separated; a failed trial is repeated after 30 s.
On older Windows we explicitly return Unsupported for process loopback;
we do not promise support for all releases of Windows 10.

EncoderCapabilities must be determined after opening the device: the mere presence of the name
NVENC/VAAPI/AMF/QSV in FFmpeg does not prove that the driver is available. The probe covers
the codec, format, resolution, GPU import and support for multiple sessions. A software fallback
requires an explicit choice in the configuration. AMF on Linux needs separate validation;
we do not assume that it is available. AV1 also depends on a check of the GPU generation.

**AV1.** FFmpeg writes AV1 to MPEG-TS as unnamed data (type 0x06) and cannot read it back from there. From the encoder to us this is enough:
our demuxer takes whole pictures with times, and `av1.rs` recognizes the keyframe and the sequence header from the OBUs themselves, not from the flag in TS.
In the other direction, for saving a clip and a long recording, AV1 goes as Matroska (`mkv.rs`, chosen in `pipe.rs`); H.264 and HEVC still go as TS.
The second picture is always H.264, and the editor also writes H.264 after the picture changes. The software encoder is libaom on Windows (the bundled FFmpeg has no SVT-AV1) and SVT-AV1 on Linux.
When AV1 is selected and nothing allowed here can encode it, `select_recording` switches to H.264 and the engine says so once (`NO_AV1`).
The trial of an AV1 encoder uses the same options as recording. When recording still fails to start for the second time in a row, the engine immediately tries H.264 with the same source.
If that works, the encoder is to blame: H.264 stays until the codec or encoder is changed or the program restarts. If not, the source is to blame and AV1 stays.

## Cloud and durability

Community accounts have a separate port, `Community` (`crates/core/src/community.rs`), and the adapter `crates/cloud/src/appwrite.rs`. The recording engine knows nothing about them:
responses go only to the settings (`gui/account.rs`) and the friends view (`gui/friends.rs`). Without a server address the port is not created, and without a session the application
connects only after you click sign in. The session is in the system store under a hash of the address + project pair, and the HTTP client does not follow redirects,
so it cannot reach another server. The server code is in `server/`, described in [server.md](server.md).

Without opening these views only the status (`gui/presence.rs`) connects, and only after the user turns it on. One background task sends in turn: a signal every 10 minutes
or after the game changes (at most once a minute), and the removal of the status when it is turned off, when the window is hidden without a game, on sign-out and when the program ends. The program
waits at most 4 seconds for the last one. It does not repeat a failed signal before the next scheduled time.

CloudUploader is the provider port; the queue and scheduler are independent of Google.
OAuth: a Desktop application, the system browser, a random state, PKCE S256,
a one-time listener on 127.0.0.1 with a random port, a timeout and cancellation. We do not put
the client secret in the application; tokens and upload session URLs go to the keyring.
The engine opens the service in the background through UploadSinkFactory: at startup and after the cloud
settings change, so a locked keyring does not delay recording. Secret Service may be unavailable or locked; we then return an error, without saving the token
in plain text. CredentialRef/UploadSession.id are only references.

The minimum scope is drive.file. Resumable upload: 8 MiB chunks, a multiple of 256 KiB,
except for the last chunk. After HTTP 308 the confirmed offset comes from Range,
and after an ambiguous error from query_status, not from the number of bytes sent.
Progress means confirmed bytes; the callback is fast and called outside capture.

SQLite WAL makes the job and checkpoint durable; user_version versions the migrations.
A claim is a transaction with a lease, renewed during the upload; after a crash the lease expires.
Network errors, 429/5xx and 403 with the reason *RateLimitExceeded are retried with jitter and a limit
of attempts; no network and `Retry-After` do not use up the limit, and the pause lasts at least as long as the server says.
Two chunks without progress end the attempt.
401 refreshes the token once, and 404 of an expired session starts a new session.
One worker sends the jobs; max_parallel_uploads is reserved. A file on Drive has the private
property `medalcraftJob` with the job id; before a retry starts from zero, it uses it to look for a finished file.
A clip is immutable from enqueue on; the worker checks the file size before sending,
and renaming a clip with an active upload is refused.
Cancelling and deleting local data are separate actions. The cloud is off
by default, and files are never shared publicly on their own.

## Interface and clip editing

The GUI runs on the main thread and the engine in Tokio; commands and events connect them. An FFmpeg process
decodes the player and thumbnails: frames go through a pipe to `slint::Image`, sound through cpal.
The player shows the thumbnail of a clip without edits until its first frame is ready, and remembers what FFmpeg said about the last 64 files. Playback scales with `flags=bilinear` (`playing_filters`); still pictures and finished files use the usual scaling.
Pictures of the timeline and waveforms are made with the lowest priority; from 30 s on, the pictures are single keyframes instead of the whole file.
An edit is a record of parameters next to the clip and does not change the original. The finished file is made
in the engine's job queue when copying, uploading or saving a new clip; the result is stored
in `.medalcraft/renders` in the clips folder. A change in the editor followed by a second without any activity is saved as a draft,
so it also survives a sudden end of the program.

Markers are milliseconds from the start of the file in the metadata (`marks`; no field means no markers). During recording they also go
to a note next to the working file, so they survive a crash. When a recording is split into files, a marker belongs to the one that was being written at that moment.

The user adds and removes them later too (`ClipPatch::Mark`). In a clip with two pictures both files get the marker, each in its own time.

A frame from a clip (`ClipEditor::frame`) goes through the same filters as the preview, but in full size, and lands in the library like a screenshot.

A clip with two pictures is opened by the identifier of the file, not the card: `Gui::clip` finds the file, `Gui::card` the whole clip. `gui/pair.rs` decides what the button copies.
A monitor region is drawn in a separate window on a picture of that monitor (`gui/region.rs`), in its pixels, so Windows scaling does not matter. Pictures of monitors in the settings are only in memory and disappear when you leave the settings;
with `test-pattern` a pattern replaces them.

A GIF (`capture/src/edit/gif.rs`) has its own color palette. Its size cannot be predicted, so the program measures it and, if needed, first reduces
the frame rate and then the picture. Below 192×108 no file is made.

Speed (`ClipEdit::speed`) is changed by `setpts` and `atempo` at the end of the filter chain. All other times in an edit are times of the original; `output_ms`
gives the length of the finished file. The preview uses the same filters.

**Parts cut out** (`ClipEdit::cuts`). `splits` are only places on the timeline where the user pressed S; they change nothing in the file. All times in an edit stay times of the original: `output_at` and
`source_at` count them over, and the preview, the markers, a GIF, the second picture and `offset_after` use the same two functions. `time_filter` in `capture/src/edit.rs` drops the frames and moves the rest together, and
`cut_sound` does the same with whole samples and fades 5 ms on both sides of a join, so that it does not click. The cuts are the last thing before the speed, so texts and the volume of parts need no changes.

**Fast saving** (`capture/src/edit/quick.rs`). When an edit only makes the clip shorter (`only_shortens`; the volume may change too, because the sound is always made again), the frames from the first keyframe of each part are copied
and only those before it, and a few at its end when they are shown out of order, are encoded.

- `mp4::video` reads the index of the file. It answers only for a plain MP4: one picture, not fragmented, not turned, starting at once. Other files, 10-bit colors and clips where less than 30% could be copied go through the full render.
- A keyframe is a place to begin only when it is closed (IDR in H.264 and HEVC): nothing after it needs anything before it.
- H.264: x264 gives its parameter sets a number that the file does not use, and both sets are written before the first frame. HEVC: the sets stand before every joined part (`hev1`). AV1: the sequence headers have to agree in size, profile and colors.
- FFmpeg writes the MP4 from a pipe with our own times, so nothing depends on how a demuxer cuts between frames.
- Then the file is checked: the number and the time of every frame from the index, and all encoded frames and the neighboring copied groups are decoded with errors not allowed and compared with the source as small pictures. Any difference means a full render, with the reason in the log.

**Picture size.** `max_lines` and `max_fps` belong to one new clip, not to the saved edit; they never enlarge anything.

**Dragging out** (`gui/drag.rs`, `platform/src/windows/drag.rs`). A press on the picture of a clip becomes a drag after 8 logical pixels, or more when the system says so, and then no click follows. The files are the same as when copying, so the engine first makes
the edited ones (`PrepareDrag`), one after another; when the button is no longer down by then, a message says that they are ready. On Windows the shell makes the data object and only `DROPEFFECT_COPY` is allowed, so nobody can move the original. The drag blocks the thread of the window until the button goes up.
Under Wayland the desktop carries the files (`linux/clipboard.rs`). Under X11 there is no dragging.

**Share window** (`core/src/share.rs`, `platform/src/windows/share.rs`). It gets the same files as a drag, and opens when they are ready. Where the system has no such window, `App.can-share` is off and the menus do not have the entry.

**The sound alone** (`capture/src/edit/sound.rs`) goes through the filters of the finished clip as one mix and is encoded with libmp3lame at 320 kb/s.

**Loudness in Settings → Audio** (`core::audio::Levels`, `gui/meters.rs`). The audio encoder measures the sound that it gets anyway, and only when somebody asked for the result within the last second. The page asks at most 15 times per second while it can be seen.
Nothing is opened for it, so the bars stay empty when nothing is recorded.

**Exported clips** (`capture/src/library/archive.rs`, `zip.rs`). A `.medalcraft` file is a ZIP without compression: `clips.json` with a format number and the descriptions, the videos, and the films of the camera and own pictures under `layers/` (they get new names in the other library). The link and the number in the cloud are left out. Such a file may come from a stranger, so:

- Names in it are only compared, never used as paths; the title and the game go through `sanitize_name` and existing files get no change.
- Packed files are refused and the sizes cannot add up to more than the archive has, so it cannot grow. The free space is checked first.
- Every video has to begin like its type says, and FFmpeg has to read its picture, in `.medalcraft/smaller`, before it moves to the library. Edits are clamped and lists and texts shortened.
- Two files of a pair get a new common number, so the same archive can be imported twice.

`capture/src/edit/fit.rs` makes a file with a size limit: the length gives the bitrate, and the bitrate gives the picture size and frame rate. x264 encodes in two
passes, and a result that is too large is made again with a lower bitrate. A MB is a million bytes, because some services count this way. Below 640×360 no file is made.
A video of two pictures is counted in the same way. A clip without edits that fits the limit is copied without encoding the picture again. `gui/fit.rs` asks for the size and remembers it.

**Shrinking new clips** (`engine/src/shrink.rs`, `capture/src/edit/shrink.rs`). This applies to clips saved from the buffer, including both files of a pair. It does not apply to long recordings (they are usually too long for such a size
and meant for further work), screenshots, imports and clips from the editor, for which the size is chosen in the window.

- A saved clip gets `shrink: true` in the metadata, so the waiting list survives a restart. The size from the settings at the time of the work counts; turning the option off removes the clips from the list.
- One file at a time, from the oldest, with FFmpeg at Idle priority and encoding on the processor. The work does not start during a game, a long recording or other encoding, or when the disk is full. Starting a game interrupts it, and it later starts from the beginning.
- The new file is made in `.medalcraft/smaller`, on the same disk. The program decodes all of it and compares the length, the number and kind of tracks, and the size with the limit.
- `ClipLibrary::replace` swaps the file with one rename, and only when the clip has the same date and size as before the work and the new file is smaller. The name, date, markers, albums and pair link stay.
- A clip that is open in the player or editor, has a draft, or is being copied or uploaded is not swapped; the finished file waits. Trash, renaming and saving an edit interrupt the work. A clip with a saved edit leaves the list, because it needs full quality.
- An error leaves the original. The work is repeated up to 3 times every 10 minutes, then the clip leaves the list with a message. A clip that is too long leaves at once.

**Overwriting the original from the editor** (`engine/src/overwrite.rs`, `capture/src/edit/remake.rs`, `capture/src/library/overwrite.rs`, `gui/overwrite.rs`).

- The new version is made in `.medalcraft/smaller`, on the same disk, with separate audio tracks. The program decodes all of it and compares the length and the number of tracks. Until then the original is untouched, so an error, lack of space, "Cancel" and closing the program change nothing.
- `ClipLibrary::overwrite` moves the original to the trash with one rename and then puts the new file in its place. An error in any step undoes everything, including the first file of a pair when the second one fails. After a power failure between these steps the original is in the trash.
- Windows refuses to rename a file that is open in a player; the engine tries for 15 s and then reports an error. The GUI closes its own preview before the command and does not open the clip until the work ends.
- The name, date, game, favorite, albums and pair stay. Markers move together with the picture. The edit, draft, link and file in the cloud are forgotten. A file of a type other than MP4 gets a new name and a new identifier.
- Changing the start or speed of one file of a pair recalculates `Pair::offset_ms` (`offset_after`). When the pictures could no longer be matched, the work does not start.
- A clip that is being uploaded or prepared is refused.

The trash is a move within the clips folder. A clip in the trash has its own key `<time in ms>~<game>~<file>` with its own description
and thumbnail, because another clip may get its former name in the meantime. `.json` files are written through a temporary file.
A damaged one stays next to it as `.bad`, and a description that cannot be read because of a disk error is never overwritten with an empty one.

Commands to the engine have no queue limit. An action on many clips is one command with a list: an error of one clip does not
stop the rest, and the library is read again once. The engine notices outside changes within 20 s, or 2 min while a game runs (`engine/src/library.rs`),
reading the folder outside its own task. The first read works the same way, so recording does not wait for a large library. When the folder disappears, the last list and one message remain. When it is already missing at startup,
the GUI tries to start the engine every 10 s.
A rejected settings file (unknown key, wrong value, read error) holds the start: the engine is not created,
so nothing is recorded or created in the clips folder. The GUI asks what to do next, and the CLI ends with an error.
Only a missing file means default settings.
One windowed application runs per settings file; another start shows the window of the first one and exits.
A closed window disappears and the icon stays in the tray. A hidden window has no player or ticker
and does not refresh views; the last engine status waits for its return. Without a tray, closing the window ends the program.
On exit the engine waits for clips being saved, new clips from the editor and imports, at most 5 minutes. After recording, the buffer lives for another minute and is then cleared.
A link to a file in Google Drive is created only on the explicit command "Upload and copy link".

**Appearance.** The model is in `core`: `look.rs` (skin, saved skins, themes), `color.rs` (contrast and derived colors), `season.rs` (dates and conditions for motion). A wrong value in `[look]` gives only its own default
and a message; the rest of the file works. When nothing was changed, there is no `[look]` section in the file and `gui/look.rs` sets nothing: the defaults are compiled into `theme.slint`, and a test makes sure of it.
In the settings the window shows the draft (`Gui::looks`), in other views what is saved. The system's light mode is read every 2 s and only with "As in the system". A font goes to Slint only after it is selected.
`engine/src/skins.rs` reads skin files. The report has appearance values without the names of skins and system fonts.

One `slint::Timer` in `gui/season.rs` moves the decorations. The window ticker checks the conditions every 250 ms and right after a game is detected; stopping removes the timer, so nothing is drawn.

## Logs and report

The `logs` crate collects `tracing` entries. The caller only puts an entry into a bounded queue (4096 places and 256 spare ones for errors);
a separate thread does the filtering, silencing of repetitions and writing. Entries that did not fit are counted, and the number goes to the file.
Errors and panics are flushed to disk at once. When the folder refuses writes, entries wait in memory (up to 2000 lines) and the attempt is repeated every 20 s.

- Every run has its own file `medalcraft-<date>-<time>-<number>-<part>.log`: up to 4 MiB per part, 50 MiB and 40 files in total. The oldest disappear first.
- Folder: `%LOCALAPPDATA%\MedalCraft\MedalCraft\data\logs` or `~/.local/share/medalcraft/logs`. With a different settings file it is the folder `<file name>.logs` next to it.
- Only the copy that stays opens the files: a second start, `--save-clip` and `--quit` write nothing. The CLI writes only to the terminal, through the same filter.
- The file `running` next to the logs disappears on a normal exit. When it is still there, the next run knows that the previous one ended with a panic, a system exception
  or suddenly. A different Windows logon session means signing out or shutting down the computer, not a crash.
- A native crash on Windows leaves the exception code and the module with an offset. A program ended without exception handling (`abort`, a damaged heap)
  and signals on Linux are visible only as a sudden end.

**Privacy has two layers.** The code does not write names: `medalcraft_core::label` gives clips, games and programs numbers that are valid within one run (`clip #3`).
The filter (`logs/src/filter.rs`) cleans what came in the text of an error: paths, file names, everything in quotation marks, addresses, tokens, the account and the computer.
Settings go through a list of allowed fields (`engine/src/disclosure.rs`). A new field does not go to the report, and a test requires a decision about it.

`runtime/src/report.rs` builds the report: the user's description, `system.txt`, `settings.txt`, `state.txt` and the newest logs, up to 8 MB in total.
The logs go through the filter a second time, because another version may have written them. The GUI shows exactly what it will save. "Copy" puts the same ZIP on the clipboard as a file, and when the clipboard does not accept files, text without the older logs (`as_text`). The program has no code that would send the report.

## Test scope

The tests cover, among others, GOP boundaries, the pipeline with a synthetic source, queue/lease, OAuth
state mismatch, cancellation, resume 308 and session expiry (an HTTP mock).
Target scope: a deterministic clock and GOP boundaries, backpressure, audio drift,
queue/lease restart, OAuth state mismatch, timeout/cancellation, resume 308,
session expiry, loss of a device and refusal by the portal. Hardware tests must
cover X11, GNOME/KDE Wayland, Wine/Proton, Windows and GPUs of different vendors.
CI does not confirm that the program works on hardware.
