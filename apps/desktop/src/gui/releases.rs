//! What changed in every version, newest first: the only place where it is written.
//! `CHANGELOG.md` is made from it (docs/development.md, "Release") and the page "What's new"
//! shows it. One short sentence for a player each, translated at least into Polish.
use super::lang::text_id;

#[derive(Clone, Copy)]
pub struct Change {
    /// Page of the settings where it is found, or empty
    pub section: &'static str,
    pub text: &'static str,
}

pub struct Release {
    /// Version and day (year, month, day); `None` for what is not out yet.
    pub out: Option<(&'static str, (i32, u32, u32))>,
    pub added: &'static [Change],
    pub changed: &'static [Change],
    pub fixed: &'static [Change],
    /// People whose reports helped
    pub thanks: &'static [Change],
}

const fn at(section: &'static str, text: &'static str) -> Change {
    Change { section, text }
}

pub const RELEASES: &[Release] = &[
    Release {
        out: None,
        added: &[
            at(
                "",
                text_id!(
                    "Live streaming to Twitch, YouTube, Kick or your own server, several at once, while clips keep working."
                ),
            ),
            at(
                "",
                text_id!(
                    "Your camera over clips, recordings and screenshots. You can still move it after recording."
                ),
            ),
            at(
                "second",
                text_id!("\"Record friends\": Discord next to the game with one click."),
            ),
            at(
                "second",
                text_id!(
                    "One film with both screens: in the corner, side by side, one above the other or 9:16."
                ),
            ),
            at(
                "games",
                text_id!(
                    "Clips named after what happened in Counter-Strike 2, Dota 2, League of Legends, Rocket League and osu!"
                ),
            ),
            at(
                "games",
                text_id!(
                    "Markers for kills, deaths and goals, and clips saved by themselves after the events you choose."
                ),
            ),
            at(
                "",
                text_id!(
                    "Cut parts out of the middle of a clip and bring them back at any time (S and Delete)."
                ),
            ),
            at(
                "",
                text_id!("Drag clips straight from MedalCraft into a chat, a browser or a folder."),
            ),
            at(
                "",
                text_id!(
                    "Export clips with their edits, markers and albums to one file, and import them on another computer."
                ),
            ),
            at(
                "",
                text_id!(
                    "Crop to 16:9, 4:3 or any shape, and save in a lower resolution or frame rate."
                ),
            ),
            at(
                "record",
                text_id!("Clips up to 60 minutes. What does not fit in memory waits on the disk."),
            ),
            at(
                "record",
                text_id!("Up to 540 frames per second, when your graphics card is fast enough."),
            ),
            at(
                "record",
                text_id!(
                    "Smooth motion, and the right colors in clips and screenshots of HDR screens."
                ),
            ),
        ],
        changed: &[
            at(
                "",
                text_id!(
                    "Shortened clips save much faster in their original quality. Saving a frame is now Shift+S."
                ),
            ),
            at(
                "app",
                text_id!(
                    "Nothing appears above protected games any more. You can change this in the settings."
                ),
            ),
        ],
        fixed: &[],
        thanks: &[],
    },
    Release {
        out: Some(("0.1.0-alpha.7", (2026, 12, 27))),
        added: &[
            at(
                "keys",
                text_id!(
                    "Several shortcuts for one action, for example one for the last 30 seconds and another for 2 minutes."
                ),
            ),
            at(
                "keys",
                text_id!(
                    "One key can do two jobs: tap it for a short clip, hold it for a long one."
                ),
            ),
            at(
                "keys",
                text_id!(
                    "Voice clipping: save a clip with your own phrase, in English or Polish. It is off by default."
                ),
            ),
            at("look", text_id!("A turquoise palette and accent color.")),
        ],
        changed: &[at(
            "keys",
            text_id!("The shortcuts have a new, simpler page."),
        )],
        fixed: &[
            at(
                "second",
                text_id!(
                    "Windows 10 no longer draws a yellow border around the recorded second screen."
                ),
            ),
            at(
                "audio",
                text_id!("Separate audio tracks for programs also work on Windows 10."),
            ),
        ],
        thanks: &[at("", text_id!("Thank you to willowowy for the feedback."))],
    },
    Release {
        out: Some(("0.1.0-alpha.6", (2026, 12, 26))),
        added: &[
            at(
                "keys",
                text_id!(
                    "A shortcut can work only when you hold its keys, so a press by accident does nothing."
                ),
            ),
            at(
                "keys",
                text_id!(
                    "Quick settings over the game, with a shortcut of their own. They are off until you set it."
                ),
            ),
            at(
                "",
                text_id!(
                    "The recording menu in the top bar records the screen or a part of it, also without a game."
                ),
            ),
            at(
                "record",
                text_id!(
                    "The clip length can also be set in Recording: with one click, a slider or by hand."
                ),
            ),
            at(
                "record",
                text_id!("Smaller clips in the AV1 format, if your graphics card supports it."),
            ),
            at(
                "",
                text_id!(
                    "The editor can overwrite the original clip. The old version goes to the trash."
                ),
            ),
        ],
        changed: &[
            at(
                "app",
                text_id!(
                    "The sound and the message come right after the shortcut. If saving fails, another message says so."
                ),
            ),
            at(
                "app",
                text_id!("Messages over the game have a new look and let the game show through."),
            ),
            at(
                "help",
                text_id!(
                    "The problem report is one ZIP file. You choose where to save it, or copy it with one click."
                ),
            ),
            at(
                "app",
                text_id!(
                    "The installer suggests the language of your system, and MedalCraft first starts in the one you choose."
                ),
            ),
        ],
        fixed: &[],
        thanks: &[],
    },
    Release {
        out: Some(("0.1.0-alpha.5", (2026, 12, 26))),
        added: &[
            at(
                "look",
                text_id!(
                    "A light and a dark look, or the one of the system, with palettes and your own colors."
                ),
            ),
            at(
                "look",
                text_id!("A choice of the font, text size, icons, spacing and width of the bars."),
            ),
            at(
                "look",
                text_id!("Your own skins, which you can save, export to a file and import."),
            ),
            at(
                "look",
                text_id!("Optional seasonal decorations. They do not move while you play."),
            ),
            at("", text_id!("Ctrl+Shift+F12 brings the default look back.")),
            at(
                "",
                text_id!("The page “What's new” with the changes of every version."),
            ),
        ],
        changed: &[],
        fixed: &[at(
            "",
            text_id!(
                "Saving the settings keeps a bitrate and a memory limit entered in their file."
            ),
        )],
        thanks: &[],
    },
    Release {
        out: Some(("0.1.0-alpha.4", (2026, 12, 26))),
        added: &[
            at(
                "second",
                text_id!(
                    "A second screen recorded next to the game: a monitor, a program or a part of the screen."
                ),
            ),
            at(
                "",
                text_id!(
                    "Both pictures are one clip in the library. You can copy both files, one of them or a joint video."
                ),
            ),
            at(
                "keys",
                text_id!("Extra shortcuts that save only the game or only the second screen."),
            ),
            at(
                "storage",
                text_id!(
                    "Copying a clip asks for the largest file size and can remember your choice."
                ),
            ),
            at(
                "storage",
                text_id!("New clips can be made smaller automatically."),
            ),
            at(
                "audio",
                text_id!(
                    "On Windows 11, music, browsers and other programs have their own audio tracks."
                ),
            ),
            at(
                "",
                text_id!("The volume of each program can be set in the player and the editor."),
            ),
            at(
                "keys",
                text_id!("Any clip length from 5 seconds to 20 minutes."),
            ),
            at(
                "",
                text_id!("Icons of games and programs next to their names."),
            ),
            at("", text_id!("Ctrl+C copies the open or selected clip.")),
        ],
        changed: &[at(
            "audio",
            text_id!("The option “Whole system” now records programs on separate tracks."),
        )],
        fixed: &[at(
            "",
            text_id!("Clips longer than about 2 minutes are no longer cut short."),
        )],
        thanks: &[],
    },
    Release {
        out: Some(("0.1.0-alpha.3", (2026, 12, 25))),
        added: &[at(
            "app",
            text_id!("The interface in 22 languages, changed without a restart."),
        )],
        changed: &[at("app", text_id!("English is now the default language."))],
        fixed: &[at(
            "",
            text_id!("Simplified Chinese characters are shown in the names of clips and games."),
        )],
        thanks: &[],
    },
    Release {
        out: Some(("0.1.0-alpha.2", (2026, 12, 25))),
        added: &[],
        changed: &[
            at(
                "record",
                text_id!("The game window is recorded by default instead of the whole screen."),
            ),
            at(
                "app",
                text_id!(
                    "The overlay shows the name of the game, the shortcut and a preview of the saved clip."
                ),
            ),
        ],
        fixed: &[at(
            "",
            text_id!("A game window that is not 16:9 is recorded without black bars."),
        )],
        thanks: &[],
    },
    Release {
        out: Some(("0.1.0-alpha.1", (2026, 12, 25))),
        added: &[
            at(
                "keys",
                text_id!("Saving the last moments of a game with one shortcut."),
            ),
            at(
                "keys",
                text_id!("Long recordings with markers, and screenshots."),
            ),
            at(
                "audio",
                text_id!(
                    "Separate tracks for the game, the microphone and, on Windows 11, the voice chat."
                ),
            ),
            at(
                "audio",
                text_id!("Optional noise reduction for the microphone."),
            ),
            at(
                "",
                text_id!("A library with albums, favorites and a trash."),
            ),
            at(
                "",
                text_id!("An editor with trimming, cropping, texts, filters, speed and volume."),
            ),
            at(
                "",
                text_id!("Copying a clip with a size limit, and up to 10 seconds of it as a GIF."),
            ),
            at(
                "app",
                text_id!("An overlay and a sound confirm that a clip is saved."),
            ),
            at(
                "app",
                text_id!("Recording continues in the system tray after the window is closed."),
            ),
            at(
                "storage",
                text_id!("A view of the disk space used, and a limit for it."),
            ),
            at(
                "help",
                text_id!("A problem report that you can read before you send it to anyone."),
            ),
        ],
        changed: &[],
        fixed: &[],
        thanks: &[],
    },
];
