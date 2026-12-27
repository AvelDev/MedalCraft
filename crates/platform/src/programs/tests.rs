use super::*;
use medalcraft_core::{
    audio::SHARED_SOUND,
    config::{ProgramAudio, ProgramRule, VoiceAudio},
};
use std::{cell::RefCell, collections::VecDeque, rc::Rc};

fn rows(all: &[(u32, u32, &str)]) -> Vec<Row> {
    all.iter()
        .map(|(pid, parent, file)| Row {
            pid: *pid,
            parent: *parent,
            file: file.to_string(),
            started_at_unix_ms: 0,
        })
        .collect()
}

fn sounds() -> ProgramSounds {
    ProgramSounds {
        voice: VoiceAudio::Auto,
        voice_programs: vec!["Discord.exe".into()],
        rules: ProgramAudio::default(),
    }
}

fn kind(file: &str) -> Category {
    category(&sounds(), &[("game.exe".into(), "Game".into())], file)
}

type Short = (u32, String, Vec<String>);

/// (root, whose, who else)
fn found(all: &[(u32, u32, &str)], sessions: &[(u32, bool)]) -> Vec<Short> {
    let sessions = sessions.iter().copied().collect();
    trees(&rows(all), &sessions, kind, |_| false)
        .into_iter()
        .map(|t| (t.root.0, t.file, t.inside))
        .collect()
}

fn one(root: u32, file: &str) -> Short {
    (root, file.into(), vec![])
}

const DESKTOP: [(u32, u32, &str); 9] = [
    (4, 0, "System"),
    (10, 4, "explorer.exe"),
    (20, 10, "Discord.exe"),
    (21, 20, "Discord.exe"),
    (22, 20, "Discord.exe"),
    (30, 10, "chrome.exe"),
    (31, 30, "chrome.exe"),
    (40, 10, "msedge.exe"),
    (41, 40, "msedge.exe"),
];

#[test]
fn programs_of_many_processes_are_one_tree() {
    assert_eq!(
        found(&DESKTOP, &[(22, true), (31, true), (41, false)]),
        [
            one(20, "Discord.exe"),
            one(30, "chrome.exe"),
            one(40, "msedge.exe")
        ]
    );
    // Two parts of one program, and a session of a process that has just ended.
    assert_eq!(
        found(&DESKTOP, &[(21, true), (22, true), (99, true)]),
        [one(20, "Discord.exe")]
    );
    assert!(found(&DESKTOP, &[]).is_empty());
}

#[test]
fn a_program_started_by_another_one_is_apart() {
    // Chrome opened by a link in Discord, whose sound comes from a part of it.
    let mut all = DESKTOP;
    all[5].1 = 20;
    assert_eq!(
        found(&all, &[(22, true), (31, true)]),
        [one(22, "Discord.exe"), one(30, "chrome.exe")]
    );
    // A launcher that is quiet itself, next to its game.
    let launcher = [
        (10, 4, "explorer.exe"),
        (50, 10, "launcher.exe"),
        (60, 50, "game.exe"),
        (61, 60, "game.exe"),
    ];
    assert_eq!(
        found(&launcher, &[(50, false), (60, true)]),
        [one(60, "game.exe")]
    );
    // It plays: Windows gives only the sum, which goes to the game.
    assert_eq!(
        found(&launcher, &[(50, true), (60, true)]),
        [(50, "game.exe".into(), vec!["launcher.exe".into()])]
    );
    // Three deep: nothing is taken twice.
    let deep = [
        (50, 10, "launcher.exe"),
        (60, 50, "game.exe"),
        (70, 60, "chrome.exe"),
    ];
    assert_eq!(
        found(&deep, &[(50, true), (60, true), (70, true)]),
        [(
            50,
            "game.exe".into(),
            vec!["chrome.exe".into(), "launcher.exe".into()]
        )]
    );
    assert_eq!(
        found(&deep, &[(50, false), (60, true), (70, true)]),
        [(60, "game.exe".into(), vec!["chrome.exe".into()])]
    );
}

#[test]
fn the_shell_never_takes_everything() {
    assert_eq!(
        found(&DESKTOP, &[(10, true), (31, true)]),
        [one(30, "chrome.exe")]
    );
    // Without anybody else its own sound is fine.
    assert_eq!(
        found(&DESKTOP[..2], &[(10, true)]),
        [one(10, "explorer.exe")]
    );
}

#[test]
fn a_window_made_by_edge_belongs_to_its_program() {
    let all = [
        (10, 4, "explorer.exe"),
        (50, 10, "WhatsApp.exe"),
        (51, 50, "msedgewebview2.exe"),
        (52, 51, "msedgewebview2.exe"),
        (60, 10, "msedgewebview2.exe"),
    ];
    assert_eq!(
        found(&all, &[(52, true), (60, true)]),
        [one(50, "WhatsApp.exe"), one(60, "msedgewebview2.exe")]
    );
}

#[test]
fn a_number_used_again_is_not_a_parent() {
    let mut all = rows(&[(50, 10, "chrome.exe"), (60, 50, "game.exe")]);
    // The process that started the game is long gone; Chrome got its number later.
    all[0].started_at_unix_ms = 2_000;
    all[1].started_at_unix_ms = 1_000;
    let both = HashMap::from([(50, true), (60, true)]);
    let found = trees(&all, &both, kind, |_| false);
    assert_eq!(
        found.iter().map(|t| t.root).collect::<Vec<_>>(),
        [(50, 2_000), (60, 1_000)]
    );
    all[0].started_at_unix_ms = 500;
    assert_eq!(trees(&all, &both, kind, |_| false).len(), 1);
}

#[test]
fn a_program_that_will_play_is_waited_for() {
    let all = rows(&DESKTOP);
    let expected = |f: &str| kind(f) != Category::Other;
    let roots = |sessions: &[(u32, bool)]| {
        let sessions = sessions.iter().copied().collect();
        let mut roots: Vec<u32> = trees(&all, &sessions, kind, expected)
            .iter()
            .map(|t| t.root.0)
            .collect();
        roots.sort_unstable();
        roots
    };
    assert_eq!(roots(&[]), [20, 30, 40]);
    assert_eq!(roots(&[(31, true)]), [20, 30, 40]);
}

/// Thousands of made-up computers: whoever plays is in exactly one tree.
#[test]
fn nobody_is_lost_or_taken_twice() {
    let mut seed = 7u32;
    let mut random = move |n: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % n
    };
    let names = [
        "game.exe",
        "Discord.exe",
        "chrome.exe",
        "a.exe",
        "msedgewebview2.exe",
    ];
    for _ in 0..3_000 {
        let mut all = vec![(4, 0, "explorer.exe")];
        for i in 1..=random(14) + 1 {
            let parent = all[random(all.len())].0;
            all.push((4 * (i as u32 + 1), parent, names[random(names.len())]));
        }
        let list = rows(&all);
        let mut sessions = HashMap::new();
        for p in &all[1..] {
            if random(2) == 0 {
                sessions.insert(p.0, random(3) > 0);
            }
        }
        let found = trees(&list, &sessions, kind, |f| f == "chrome.exe");
        let forest = Forest::new(&list);
        for (pid, plays) in &sessions {
            let holding: Vec<&Tree> = found
                .iter()
                .filter(|t| forest.tree(t.root.0).contains(pid))
                .collect();
            assert!(holding.len() <= 1, "{all:?} {sessions:?} {found:?}");
            if *plays {
                let [tree] = holding[..] else {
                    panic!("{pid} is lost: {all:?} {sessions:?} {found:?}")
                };
                // On the track of its program, or the program is named as one inside.
                let file = &forest.rows[&forest.owner(*pid)].file;
                assert!(tree.file == *file || tree.inside.contains(file));
            }
        }
        for a in &found {
            for b in found.iter().filter(|b| b.root != a.root) {
                let apart = forest.tree(a.root.0).is_disjoint(&forest.tree(b.root.0));
                assert!(apart, "{all:?} {found:?}");
            }
        }
    }
}

#[test]
fn a_short_pause_does_not_change_the_streams() {
    let mut recent = Recent::default();
    let start = Instant::now();
    let mut at = |seconds, plays| {
        let mut sounds = HashMap::from([(8, plays)]);
        recent.update(&mut sounds, start + Duration::from_secs(seconds));
        sounds[&8]
    };
    assert_eq!(
        [at(0, false), at(1, true), at(9, false), at(12, false)],
        [false, true, true, false]
    );
}

type Packets = VecDeque<(Duration, Vec<f32>)>;

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Packets>>);

impl Source for Fake {
    fn read(&mut self) -> Result<Option<(Duration, Vec<f32>)>, String> {
        Ok(self.0.borrow_mut().pop_front())
    }
}

/// A computer whose programs play a constant value; frames can be counted exactly.
struct Computer {
    router: Router<Fake>,
    names: TrackNames,
    whole: Fake,
    programs: HashMap<Id, (Fake, f32)>,
    now: Duration,
    out: Vec<f32>,
    /// Sum of all that was played, sample by sample.
    played: Vec<f32>,
}

const START: Duration = Duration::from_secs(100);

impl Computer {
    fn new(sounds: ProgramSounds) -> Self {
        let (names, whole) = (TrackNames::default(), Fake::default());
        let tracks = Tracks::new(sounds, names.clone());
        Self {
            router: Router::new(START, tracks, Some(whole.clone())),
            names,
            whole,
            programs: HashMap::new(),
            now: START,
            out: Vec::new(),
            played: Vec::new(),
        }
    }

    fn found(pid: u32, file: &str) -> Found {
        Found {
            tree: Tree {
                root: (pid, u64::from(pid)),
                owner: pid,
                file: file.into(),
                inside: vec![],
            },
            name: None,
            path: None,
        }
    }

    /// Programs as (number, file, loudness) for a time in steps of 10 ms.
    fn play(&mut self, ms: usize, all: &[(u32, &str, f32)]) {
        self.play_secretly(ms, all, 0.0);
    }

    fn play_secretly(&mut self, ms: usize, all: &[(u32, &str, f32)], secret: f32) {
        let list: Vec<Found> = all.iter().map(|p| Self::found(p.0, p.1)).collect();
        let programs = &mut self.programs;
        while self.router.follow(&list, |f| {
            let fake = Fake::default();
            programs.insert(f.tree.root, (fake.clone(), 0.0));
            Ok(fake)
        }) {}
        for p in all {
            self.programs.get_mut(&(p.0, u64::from(p.0))).unwrap().1 = p.2;
        }
        for _ in 0..ms / 10 {
            let mut sum = secret;
            for p in all {
                let (fake, level) = &self.programs[&(p.0, u64::from(p.0))];
                fake.0
                    .borrow_mut()
                    .push_back((self.now, vec![*level; BLOCK * CHANNELS]));
                sum += level;
            }
            let block = vec![sum; BLOCK * CHANNELS];
            self.played.extend(&block);
            self.whole.0.borrow_mut().push_back((self.now, block));
            self.now += time_of(BLOCK);
            self.pump(self.now);
        }
    }

    fn pump(&mut self, now: Duration) {
        if let Some((pts, samples)) = self.router.pump(now) {
            assert_eq!(
                pts,
                START + time_of(self.out.len() / WIDTH),
                "no hole, no repeat"
            );
            self.out.extend(samples);
        }
    }

    /// Left side of a track.
    fn track(&self, n: u8) -> Vec<f32> {
        self.out
            .iter()
            .skip(usize::from(n) * CHANNELS)
            .step_by(WIDTH)
            .copied()
            .collect()
    }

    fn end(&mut self) {
        self.router.follow(&[], |_| Err(String::new()));
        self.pump(self.now + LAG);
        let ours: Vec<f32> = self
            .out
            .as_chunks::<WIDTH>()
            .0
            .iter()
            .flat_map(|r| {
                [
                    r.iter().step_by(2).sum::<f32>(),
                    r.iter().skip(1).step_by(2).sum(),
                ]
            })
            .collect();
        assert_eq!(ours.len(), self.played.len());
        let worst = ours.iter().zip(&self.played).map(|(a, b)| (a - b).abs());
        assert!(worst.fold(0.0, f32::max) < 1e-5, "the tracks are the whole");
    }

    fn files(&self) -> Vec<(u8, String)> {
        self.names
            .all()
            .into_iter()
            .map(|(n, h)| (n, h.program.file))
            .collect()
    }
}

#[test]
fn programs_come_and_go_on_time_and_the_sum_is_the_whole() {
    let mut pc = Computer::new(sounds());
    pc.play(1_000, &[(1, "game.exe", 0.25)]);
    // Spotify is there but quiet, so it takes no track before Chrome does.
    pc.play(500, &[(1, "game.exe", 0.25), (2, "Spotify.exe", 0.0)]);
    pc.play(
        500,
        &[
            (1, "game.exe", 0.25),
            (2, "Spotify.exe", 0.0),
            (3, "chrome.exe", 0.125),
        ],
    );
    pc.play(1_000, &[(2, "Spotify.exe", 0.5), (3, "chrome.exe", 0.125)]);
    pc.play(500, &[(3, "chrome.exe", 0.125)]);
    // Started again, with another number.
    pc.play(500, &[(3, "chrome.exe", 0.125), (9, "Spotify.exe", 0.5)]);
    pc.end();
    let files = [(0, "game.exe"), (1, "chrome.exe"), (2, "Spotify.exe")];
    assert_eq!(pc.files(), files.map(|(n, f)| (n, f.to_owned())));
    let ms = |ms: usize| ms * RATE / 1_000;
    let changes = |track: Vec<f32>| -> Vec<(usize, f32)> {
        let first = [(0, track[0])];
        let later = (1..track.len()).filter(|i| track[*i] != track[i - 1]);
        first
            .into_iter()
            .chain(later.map(|i| (i, track[i])))
            .collect()
    };
    assert_eq!(changes(pc.track(0)), [(0, 0.25), (ms(2_000), 0.0)]);
    assert_eq!(changes(pc.track(1)), [(0, 0.0), (ms(1_500), 0.125)]);
    assert_eq!(
        changes(pc.track(2)),
        [
            (0, 0.0),
            (ms(2_000), 0.5),
            (ms(3_000), 0.0),
            (ms(3_500), 0.5)
        ]
    );
    assert!(pc.router.problem().is_none());
}

#[test]
fn too_many_programs_share_the_last_track() {
    let mut pc = Computer::new(sounds());
    let files: Vec<String> = (0..15).map(|n| format!("p{n}.exe")).collect();
    let all: Vec<(u32, &str, f32)> = files
        .iter()
        .zip(1..)
        .map(|(f, n)| (n, f.as_str(), 0.0625))
        .collect();
    for n in 1..=all.len() {
        pc.play(100, &all[..n]);
    }
    pc.end();
    let names = pc.names.all();
    assert_eq!(names.len(), usize::from(PROGRAM_TRACKS));
    assert!(names[&SHARED_TRACK].program.is_shared());
    let last = *pc.track(SHARED_TRACK).last().unwrap();
    assert_eq!(last, 4.0 * 0.0625);
}

#[test]
fn rules_share_or_leave_out() {
    let mut chosen = sounds();
    chosen.rules.others = ProgramRule::Together;
    chosen.rules.music = ProgramRule::Off;
    let mut pc = Computer::new(chosen);
    let all = [
        (1, "a.exe", 0.25),
        (2, "b.exe", 0.125),
        (3, "Spotify.exe", 0.5),
        (4, "Discord.exe", 0.0625),
    ];
    pc.play(8_000, &all);
    assert_eq!(
        pc.files(),
        [(0, "Discord.exe".to_owned()), (SHARED_TRACK, String::new())]
    );
    assert!(pc.track(SHARED_TRACK)[..RATE].iter().all(|s| *s == 0.375));
    assert!(pc.router.problem().is_none(), "left out on purpose");
}

#[test]
fn a_program_turns_out_to_be_a_game() {
    let mut pc = Computer::new(sounds());
    pc.play(500, &[(1, "new.exe", 0.25)]);
    assert_eq!(pc.names.all()[&0].program.category, Category::Other);
    pc.router
        .tracks
        .set_games(vec![("New.exe".into(), "New game".into())]);
    pc.play(500, &[(1, "new.exe", 0.25)]);
    let program = pc.names.all()[&0].program.clone();
    assert_eq!(
        (program.category, program.name.as_str()),
        (Category::Game, "New game")
    );
    assert_eq!(pc.names.all().len(), 1);
}

#[test]
fn sound_that_no_program_admits_is_reported() {
    let mut pc = Computer::new(sounds());
    let all = [(1, "game.exe", 0.25)];
    let mut said = Vec::new();
    for second in 0..14 {
        // A moment of it does not matter, for example while a program starts.
        let secret = if [1, 2].contains(&second) || (4..11).contains(&second) {
            0.5
        } else {
            0.0
        };
        pc.play_secretly(1_000, &all, secret);
        said.push(pc.router.problem());
    }
    let at: Vec<usize> = (0..14).filter(|i| said[*i].is_some()).collect();
    assert_eq!(said[at[0]].as_deref(), Some(SOUND_IS_MISSING));
    assert!(
        at[0] >= 8 && at[0] <= 10 && *at.last().unwrap() <= 12,
        "{at:?}"
    );
}

#[test]
fn programs_that_cannot_be_told_apart_are_named() {
    let mut pc = Computer::new(sounds());
    let mut found = Computer::found(1, "game.exe");
    found.tree.inside = vec!["launcher.exe".into()];
    pc.router.follow(&[found], |_| Ok(Fake::default()));
    let text = pc.router.problem().unwrap();
    assert_eq!(text, format!("{SHARED_SOUND}\"game.exe, launcher.exe\""));
}

/// A program that answers late, or not at all for a while, does not lose or move anything.
#[test]
fn a_stream_that_is_late_keeps_its_place() {
    let ms = Duration::from_millis;
    let mut m = Mixer::new(ms(1_000), 1);
    let ids = || [1u8, 2].into_iter();
    m.add(1, Some(0), ms(1_000), &[0.25; 9_600 * CHANNELS]);
    let (_, first) = m.take(ms(1_300), ids()).unwrap();
    assert_eq!(first.len(), 9_600 * CHANNELS, "as far as both have come");
    m.add(1, Some(0), ms(1_200), &[0.25; 9_600 * CHANNELS]);
    m.add(2, Some(0), ms(1_200), &[0.5; 480 * CHANNELS]);
    assert_eq!(
        m.take(ms(1_500), ids()).unwrap().1.len(),
        480 * CHANNELS,
        "waits for the late one"
    );
    m.add(2, Some(0), ms(1_210), &[0.5; 9_120 * CHANNELS]);
    let (at, rest) = m.take(ms(1_600), ids()).unwrap();
    assert_eq!(at, ms(1_210));
    assert!(rest.iter().all(|s| *s == 0.75) && rest.len() == 9_120 * CHANNELS);
    // It hangs: after a second the others go on.
    assert!(m.take(ms(2_000), ids()).is_none());
    assert!(m.take(ms(3_000), ids()).is_some());
}
