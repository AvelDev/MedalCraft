use super::*;
use crate::encoder::FfmpegEncoderProbe;
use medalcraft_core::{
    live::LiveDestination,
    programs::TrackNames,
    video::{CaptureTarget, EncoderConfig, HardwareEncoder, VideoConfig},
};
use std::path::{Path, PathBuf};

const RATE: u32 = 30;

fn ffmpeg() -> Option<Ffmpeg> {
    let found = Ffmpeg::locate(None).ok();
    if found.is_none() {
        eprintln!("skipping: no ffmpeg");
    }
    found
}

/// A picture of 320x180, a tone of 440 Hz in the game and one of 2000 Hz in the microphone.
fn recorded(ffmpeg: &Ffmpeg, codec: &str, seconds: u32, at: Duration) -> Vec<EncodedPacket> {
    let args = format!(
        "-loglevel error -f lavfi -i testsrc2=s=320x180:r={RATE}:d={seconds} \
         -f lavfi -i sine=440:r=48000:d={seconds} -f lavfi -i sine=2000:r=48000:d={seconds} \
         -map 0 -map 1 -map 2 -pix_fmt yuv420p -c:v {codec} -g {RATE} -bf 0 \
         -c:a aac -ac 2 -f mpegts pipe:1"
    );
    let stream = ffmpeg.run(args.split_whitespace()).unwrap();
    let mut demux = TsDemuxer::new();
    let mut units = demux.push(&stream);
    units.extend(demux.flush());
    let first = units.iter().filter_map(|u| u.pts).min().unwrap();
    let mut out = Vec::new();
    for u in units {
        let codec = ts::codec_for_stream_type(u.stream_type).unwrap();
        let mut packet = EncodedPacket {
            track: match u.pid {
                0x101 => TrackId::GAME_AUDIO,
                0x102 => TrackId::MICROPHONE,
                _ => TrackId::VIDEO,
            },
            codec,
            pts: at + ts::ticks_to_duration(u.pts.unwrap() - first),
            dts: Duration::ZERO,
            duration: Duration::from_secs(1) / RATE,
            keyframe: bitstream::is_keyframe(codec, &u.data),
            data: u.data.into(),
        };
        packet.dts = packet.pts;
        if codec.is_video() {
            out.push(packet);
            continue;
        }
        let mut frames = AdtsSplitter::default();
        frames.push(packet.data.fresh());
        while let Some((_, frame)) = frames.next_frame() {
            (packet.data, packet.duration) = (frame.into(), AAC_FRAME);
            out.push(packet.clone());
            packet.pts += AAC_FRAME;
            packet.dts = packet.pts;
        }
    }
    out.sort_by_key(|p| p.dts);
    out
}

fn source(codec: Codec, encoder: EncoderBackend, tracks: &[TrackId]) -> LiveSource {
    LiveSource {
        video: VideoConfig {
            canvas: None,
            blend: Default::default(),
            hdr: false,
            target: CaptureTarget::TestPattern,
            width: 320,
            height: 180,
            fps: RATE,
            encoder: EncoderConfig {
                backend: EncoderBackend::Software,
                codec,
                bitrate: 1_000_000,
                keyframe_interval: Duration::from_secs(1),
            },
            draw_cursor: false,
            paired: false,
            sparse: false,
        },
        tracks: tracks.to_vec(),
        programs: TrackNames::default(),
        encoder,
    }
}

fn free_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

/// FFmpeg as a server that writes what it gets.
struct Server(Child, PathBuf);

impl Server {
    fn start(ffmpeg: &Ffmpeg, url: &str, file: PathBuf) -> Self {
        let mut args: Vec<String> = words("-loglevel error -nostdin").collect();
        if url.starts_with("rtmp") {
            args.extend(words("-listen 1 -timeout 30"));
        }
        args.extend(["-i".into(), url.into()]);
        args.extend(words("-map 0 -c copy -flush_packets 1 -y"));
        let child = ffmpeg
            .command()
            .args(args)
            .arg(&file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        Self(child, file)
    }

    fn end(mut self) -> PathBuf {
        let until = Instant::now() + Duration::from_secs(8);
        while Instant::now() < until && self.0.try_wait().unwrap().is_none() {
            std::thread::sleep(Duration::from_millis(50));
        }
        self.kill()
    }

    fn kill(&mut self) -> PathBuf {
        let _ = self.0.kill();
        let _ = self.0.wait();
        self.1.clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.kill();
    }
}

fn settings(size: (u32, u32), servers: &[(LiveService, String)]) -> LiveSettings {
    let mut s = LiveSettings {
        width: size.0,
        height: size.1,
        fps: RATE,
        bitrate: 2_000_000,
        ..LiveSettings::default()
    };
    for (service, server) in servers {
        *s.destination_mut(*service) = LiveDestination {
            enabled: true,
            server: server.clone(),
        };
    }
    s
}

fn streamer(ffmpeg: &Ffmpeg) -> FfmpegLiveStreamer {
    let keys: KeyReader = Arc::new(|service| Ok(Some(format!("key-of-{}", service.id()))));
    FfmpegLiveStreamer::new(ffmpeg.clone(), keys)
}

/// Gives the packets at the time that they have.
fn play(stream: &mut dyn LiveStream, packets: &[EncodedPacket], mut look: impl FnMut(f64)) {
    let (begun, first) = (Instant::now(), packets[0].dts);
    for p in packets {
        let at = p.dts - first;
        if let Some(early) = at.checked_sub(begun.elapsed()) {
            std::thread::sleep(early);
        }
        stream.push(p);
        look(at.as_secs_f64());
    }
}

fn probe(ffmpeg: &Ffmpeg, file: &Path) -> String {
    let args = "-v error -show_entries stream=codec_name,width,height -show_entries \
                format=duration -of csv=p=0";
    let out = std::process::Command::new(ffmpeg.ffprobe().unwrap())
        .args(words(args))
        .arg(file)
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n")
}

fn length(ffmpeg: &Ffmpeg, file: &Path) -> f64 {
    let text = probe(ffmpeg, file);
    text.lines()
        .last()
        .and_then(|l| l.parse().ok())
        .unwrap_or(0.0)
}

/// Loudness of one tone in dB.
fn loudness(ffmpeg: &Ffmpeg, file: &Path, tone: u32) -> f64 {
    let out = ffmpeg
        .command()
        .arg("-i")
        .arg(file)
        .args(["-vn", "-af"])
        .arg(format!(
            "bandpass=f={tone}:width_type=h:w=50,bandpass=f={tone}:width_type=h:w=50,volumedetect"
        ))
        .args(["-f", "null", "-"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stderr).into_owned();
    let mean = text.split("mean_volume: ").nth(1).unwrap();
    mean.split(' ').next().unwrap().parse().unwrap()
}

/// Every picture can be decoded.
fn is_whole(ffmpeg: &Ffmpeg, file: &Path) -> bool {
    let mut command = ffmpeg.command();
    command.args(["-v", "error", "-i"]).arg(file);
    let out = command.args(["-f", "null", "-"]).output().unwrap();
    out.status.success() && out.stderr.is_empty()
}

#[test]
fn a_picture_that_fits_goes_out_as_it_is_to_all() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let services = [LiveService::Twitch, LiveService::Youtube, LiveService::Kick];
    let (mut servers, mut places) = (Vec::new(), Vec::new());
    for service in services {
        let url = format!("rtmp://127.0.0.1:{}/live", free_port());
        let file = dir.path().join(format!("{}.flv", service.id()));
        let listen = format!("{url}/key-of-{}", service.id());
        servers.push(Server::start(&ffmpeg, &listen, file));
        places.push((service, url));
    }
    // One that is not there at all.
    let gone = format!("rtmp://127.0.0.1:{}/live", free_port());
    places.push((LiveService::Server, gone));
    let packets = recorded(&ffmpeg, "libx264", 7, Duration::from_secs(100));
    std::thread::sleep(Duration::from_millis(500));
    let mut stream = streamer(&ffmpeg)
        .start(&settings((320, 180), &places))
        .unwrap();
    let tracks = [TrackId::GAME_AUDIO, TrackId::MICROPHONE];
    stream.source(source(Codec::H264, EncoderBackend::Software, &tracks));
    play(&mut *stream, &packets, |_| {});
    let status = stream.status();
    assert!(status.as_recorded && status.is_on_air(), "{status:?}");
    let live = |l: &&LiveLinkStatus| l.link == LiveLink::Live && l.kbps > 50;
    assert_eq!(status.links.iter().filter(live).count(), 3, "{status:?}");
    assert!(matches!(
        status.links[3].link,
        LiveLink::Waiting(_) | LiveLink::Connecting
    ));
    assert!(status.links[3].problem.is_some());
    assert_eq!(status.links[0].dropped, 0);
    stream.stop();
    for server in servers {
        let file = server.end();
        let about = probe(&ffmpeg, &file);
        assert!(about.starts_with("h264,320,180\naac\n"), "{about}");
        assert!(length(&ffmpeg, &file) > 4.5, "{about}");
        assert!(is_whole(&ffmpeg, &file));
        assert!(loudness(&ffmpeg, &file, 440) > -35.0);
        assert!(loudness(&ffmpeg, &file, 2000) > -35.0);
    }
}

#[test]
fn another_size_is_encoded_again_and_sounds_stay_out() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let url = format!("rtmp://127.0.0.1:{}/live", free_port());
    let listen = format!("{url}/key-of-server");
    let server = Server::start(&ffmpeg, &listen, dir.path().join("a.flv"));
    let packets = recorded(&ffmpeg, "libx264", 8, Duration::from_secs(200_000));
    let mut settings = settings((640, 480), &[(LiveService::Server, url)]);
    settings.sounds.microphone = false;
    let mut stream = streamer(&ffmpeg).start(&settings).unwrap();
    // The voice is expected and never comes; it must not hold the others back.
    let tracks = [TrackId::GAME_AUDIO, TrackId::VOICE, TrackId::MICROPHONE];
    let one = source(Codec::H264, EncoderBackend::Software, &tracks);
    stream.source(one.clone());
    // The capture starts again on the way.
    let half = packets
        .iter()
        .position(|p| p.keyframe && p.dts.as_secs() >= 200_004);
    let (a, b) = packets.split_at(half.unwrap());
    play(&mut *stream, a, |_| {});
    stream.source(one);
    play(&mut *stream, b, |_| {});
    std::thread::sleep(Duration::from_millis(500));
    let status = stream.status();
    assert!(!status.as_recorded && status.is_on_air(), "{status:?}");
    assert_eq!(status.all_dropped(), 0, "{status:?}");
    stream.stop();
    let file = server.end();
    let about = probe(&ffmpeg, &file);
    assert!(about.starts_with("h264,640,480\naac\n"), "{about}");
    assert!(length(&ffmpeg, &file) > 4.0, "{about}");
    assert!(is_whole(&ffmpeg, &file));
    assert!(loudness(&ffmpeg, &file, 440) > -35.0);
    assert!(loudness(&ffmpeg, &file, 2000) < -60.0);
}

#[test]
fn a_destination_that_comes_back_is_live_again() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let place = |name: &str| {
        (
            format!("rtmp://127.0.0.1:{}/live", free_port()),
            name.to_owned(),
        )
    };
    let (lost, steady) = (place("twitch"), place("youtube"));
    let listen = |(url, key): &(String, String), file: &str| {
        Server::start(
            &ffmpeg,
            &format!("{url}/key-of-{key}"),
            dir.path().join(file),
        )
    };
    let other = listen(&steady, "steady.flv");
    let mut first = Some(listen(&lost, "first.flv"));
    let mut second = None;
    let packets = recorded(&ffmpeg, "libx264", 16, Duration::from_secs(5));
    let places = [
        (LiveService::Twitch, lost.0.clone()),
        (LiveService::Youtube, steady.0.clone()),
    ];
    let mut stream = streamer(&ffmpeg)
        .start(&settings((320, 180), &places))
        .unwrap();
    stream.source(source(
        Codec::H264,
        EncoderBackend::Software,
        &[TrackId::GAME_AUDIO],
    ));
    let half = packets
        .iter()
        .position(|p| p.keyframe && p.dts.as_secs() >= 10);
    let (a, b) = packets.split_at(half.unwrap());
    play(&mut *stream, a, |_| {});
    assert_eq!(stream.status().links[0].link, LiveLink::Live);
    first.take().unwrap().kill();
    play(&mut *stream, b, |at| {
        if at > 1.0 && second.is_none() {
            second = Some(listen(&lost, "second.flv"));
        }
    });
    let status = stream.status();
    assert!(status.links[0].dropped > 0, "{status:?}");
    assert!(
        status.links.iter().all(|l| l.link == LiveLink::Live),
        "{status:?}"
    );
    assert_eq!(status.links[1].dropped, 0, "the other one lost nothing");
    stream.stop();
    let back = second.unwrap().end();
    assert!(length(&ffmpeg, &back) > 2.0);
    assert!(is_whole(&ffmpeg, &back));
    assert!(length(&ffmpeg, &other.end()) > 12.0);
}

#[test]
fn a_stream_goes_over_srt() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let protocols = ffmpeg.run(["-protocols"]).unwrap();
    if !String::from_utf8_lossy(&protocols).contains("srt") {
        eprintln!("skipping: no srt");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let url = format!("srt://127.0.0.1:{}", free_port());
    let listen = format!("{url}?mode=listener&listen_timeout=20000000");
    let server = Server::start(&ffmpeg, &listen, dir.path().join("a.ts"));
    // Enough for another try, because the listener may be late on a busy computer.
    let packets = recorded(&ffmpeg, "libx264", 7, Duration::from_secs(12));
    let places = [(LiveService::Server, url)];
    let mut stream = streamer(&ffmpeg)
        .start(&settings((320, 180), &places))
        .unwrap();
    stream.source(source(
        Codec::H264,
        EncoderBackend::Software,
        &[TrackId::GAME_AUDIO],
    ));
    play(&mut *stream, &packets, |_| {});
    let status = stream.status();
    assert!(status.is_on_air(), "{status:?}");
    stream.stop();
    let file = server.end();
    assert!(probe(&ffmpeg, &file).contains("h264,320,180"));
    assert!(length(&ffmpeg, &file) > 3.0);
}

/// Everything between the recorded pictures and the destinations, in every way that this
/// computer has.
#[test]
fn every_way_of_encoding_gives_the_size_of_the_stream() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let known = FfmpegEncoderProbe::new(ffmpeg.clone())
        .capabilities()
        .unwrap_or_default();
    let mut backends = vec![EncoderBackend::Software];
    backends.extend(known.iter().map(|c| c.backend));
    backends.dedup();
    let settings = settings((640, 360), &[]);
    for (codec, name) in [(Codec::H264, "libx264"), (Codec::Hevc, "libx265")] {
        let packets = recorded(&ffmpeg, name, 2, Duration::from_secs(5));
        let first = packets.iter().find(|p| p.codec.is_video()).unwrap();
        for backend in &backends {
            let source = source(codec, *backend, &[TrackId::GAME_AUDIO, TrackId::MICROPHONE]);
            for way in ways(*backend) {
                let shared = Arc::new(Shared {
                    links: Vec::new(),
                    state: Mutex::default(),
                    child: Mutex::new(None),
                    ended: AtomicBool::new(false),
                });
                let begin = Begin {
                    ffmpeg: &ffmpeg,
                    settings: &settings,
                    source: &source,
                    first,
                    sets: bitstream::parameter_sets(codec, first.data.fresh()),
                    heads: &BTreeMap::new(),
                    way: Some(*way),
                };
                let mut mixer = Mixer::start(begin, &shared).unwrap();
                let sounds = LiveSounds::default();
                let written = packets
                    .iter()
                    .try_for_each(|p| mixer.write(p, &sounds, &source));
                let made = Arc::clone(&mixer.made);
                let said = mixer.finish(&shared);
                let made = made.load(Ordering::Relaxed);
                eprintln!("{codec:?} {backend:?} {way:?}: {made} {said:?}");
                if *way == Way::Processor {
                    assert!(made && written.is_ok(), "{backend:?}: {said:?}");
                    let last = lock(&shared.state).last[0];
                    assert!(last > Duration::from_millis(6800), "{last:?}");
                }
            }
        }
    }
}

#[test]
fn only_a_picture_like_the_stream_goes_out_as_it_is() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let packets = recorded(&ffmpeg, "libx264", 1, Duration::ZERO);
    let first = packets.iter().find(|p| p.codec.is_video()).unwrap();
    assert_eq!(bitstream::h264_size(first.data.fresh()), Some((320, 180)));
    let same = source(Codec::H264, EncoderBackend::Software, &[]);
    let settings = settings((320, 180), &[]);
    assert!(fits(&same, &settings, first));
    let differs = |change: fn(&mut VideoConfig)| {
        let mut other = same.clone();
        change(&mut other.video);
        !fits(&other, &settings, first)
    };
    assert!(differs(|v| v.fps = 60));
    assert!(differs(|v| v.encoder.codec = Codec::Hevc));
    assert!(differs(|v| v.encoder.bitrate = 1_500_000));
    assert!(differs(
        |v| v.encoder.keyframe_interval = Duration::from_secs(4)
    ));
    assert!(differs(|v| v.sparse = true));
    let larger = LiveSettings {
        width: 640,
        ..settings
    };
    assert!(!fits(&same, &larger, first));
}

#[test]
fn without_a_key_nothing_starts() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let keys: KeyReader = Arc::new(|s| Ok((s == LiveService::Kick).then(|| "secret-key".into())));
    let streamer = FfmpegLiveStreamer::new(ffmpeg, keys);
    let mut s = settings((320, 180), &[]);
    assert!(streamer.start(&s).is_err(), "nothing is chosen");
    s.twitch.enabled = true;
    let why = streamer.start(&s).err().unwrap().to_string();
    assert!(why.contains("key is missing"), "{why}");
    s.kick.enabled = true;
    let stream = streamer.start(&s).unwrap();
    let status = stream.status();
    assert!(status.links[0].problem.is_some() && status.links[1].problem.is_none());
    assert!(!format!("{status:?}").contains("secret"));
    // Nothing connects before the first picture.
    assert_eq!(status.links[1].link, LiveLink::Ready);
    stream.stop();
}

/// The key goes only into the connection.
#[test]
fn no_process_gets_a_key() {
    let settings = settings((640, 360), &[]);
    let source = source(Codec::H264, EncoderBackend::Nvenc, &[TrackId::GAME_AUDIO]);
    let first = EncodedPacket {
        track: TrackId::VIDEO,
        codec: Codec::H264,
        pts: Duration::ZERO,
        dts: Duration::ZERO,
        duration: Duration::ZERO,
        keyframe: true,
        data: Vec::new().into(),
    };
    let Some(ffmpeg) = ffmpeg() else { return };
    let begin = Begin {
        ffmpeg: &ffmpeg,
        settings: &settings,
        source: &source,
        first: &first,
        sets: Vec::new(),
        heads: &BTreeMap::new(),
        way: Some(Way::Cuda),
    };
    let args = mixer_args(&begin, 1).unwrap().join(" ");
    assert!(args.contains("-rc cbr") && args.contains("-maxrate 2000000 -bufsize 4000000"));
    assert!(args.contains("-g 60") && args.ends_with("pipe:1"));
    assert!(!args.contains("rtmp") && !args.contains("key-of"));
}
