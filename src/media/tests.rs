use super::*;
use crate::{
    engine::Engine,
    mixer::TrackMix,
    model::{Point, Track},
};
fn fixture() -> Project {
    let pcm = (0..96000)
        .flat_map(|i| {
            [440., 1100.]
                .map(|hz| (std::f64::consts::TAU * hz * i as f64 / 48000.).sin() as f32 * 0.25)
        })
        .collect();
    Project {
        bpm: 120.,
        bars: 1,
        master: 1.,
        mix: Default::default(),
        mastering: Default::default(),
        tracks: vec![Track {
            uid: 5,
            name: "Calibrage".into(),
            instrument: "audio".into(),
            volume: 1.,
            pan: 0.,
            mute: false,
            solo: false,
            notes: vec![],
            audio: AudioClip {
                media: "tone".into(),
                frames: 96000,
                pcm: Arc::new(pcm),
                offset: 0,
                peaks: vec![0.25],
            },
        }],
    }
}
fn temp() -> Staging {
    let dir = std::env::temp_dir().join(unique());
    std::fs::create_dir(&dir).unwrap();
    Staging(dir)
}
fn play(p: Project, n: usize) -> Vec<f32> {
    let mut engine = Engine::new(48000);
    engine.set_project(Arc::new(p));
    engine.set_looping(false);
    engine.set_playing(true);
    let mut out = vec![0.; n * 2];
    for chunk in out.chunks_mut(1024) {
        engine.render(chunk);
    }
    out
}
#[test]
fn mono_resampling_invalid_input_and_clip_start() {
    let mut source = 44100u32.to_le_bytes().to_vec();
    source.extend(1u32.to_le_bytes());
    for _ in 0..4410 {
        source.extend(0.25f32.to_le_bytes());
    }
    let data = decode(source.as_slice()).unwrap();
    assert_eq!(data.len(), 9600);
    assert!(data[128..9500].iter().all(|v| (*v - 0.25).abs() < 0.00001));
    source.pop();
    assert!(decode(source.as_slice()).is_err());
    assert!(decode(&b"broken!!"[..]).is_err());
    let mut p = fixture();
    p.tracks[0].audio.offset = 1;
    let expected = p.tracks[0].audio.pcm.clone();
    let out = play(p, 96000);
    assert!(out[..12000].iter().all(|x| *x == 0.));
    assert_eq!(&out[12000..], &expected[..180000]);
}
fn routed() -> Project {
    let mut p = fixture();
    let mut second = p.tracks[0].clone();
    second.uid = 9;
    second.name = "Percussions".into();
    second.volume = 0.3;
    second.pan = 0.5;
    second.audio.offset = 2;
    p.tracks.push(second);
    p.mix.groups[0].bus = 2;
    p.mix.groups[0].strip.gain = 0.7;
    p.mix.buses[1].pan = -0.2;
    p.mix.time = 880.;
    p.mix.feedback = 0.2;
    for uid in [5, 9] {
        let mut t = TrackMix {
            uid,
            group: 1,
            sends: [0.3, 0.5],
            ..Default::default()
        };
        t.strip.comp = true;
        t.strip.eq = true;
        t.strip.mid = 2.;
        t.curves[1] = vec![
            Point {
                step: 0,
                value: 0.1,
            },
            Point {
                step: 14,
                value: 0.7,
            },
        ];
        p.mix.tracks.push(t);
    }
    p
}
#[test]
fn portable_session_deduplicates_clips_and_replays_automation() {
    let temp = temp();
    let mut p = routed();
    p.mastering.enabled = true;
    p.mastering.multi = true;
    p.mastering.limiter = true;
    p.mastering.trim = 2.;
    let path = temp.0.join("portable.fluent");
    files::save(&path, &p, None, vec![]).unwrap();
    let relocated = temp.0.join("moved.fluent");
    std::fs::rename(&path, &relocated).unwrap();
    let doc = files::load(&relocated).unwrap();
    assert_eq!(doc.project, p);
    assert!(Arc::ptr_eq(
        &doc.project.tracks[0].audio.pcm,
        &doc.project.tracks[1].audio.pcm
    ));
    assert!(std::fs::metadata(&relocated).unwrap().len() < 800000);
    let live = play(p, 144000);
    assert_eq!(live, play(doc.project.clone(), 144000));
    let mut wav = std::io::Cursor::new(Vec::new());
    wav::render(&mut wav, Arc::new(doc.project), None).unwrap();
    let bounce = &wav.get_ref()[44..];
    assert!(bounce.len() > live.len() * 2);
    for (s, v) in bounce.chunks_exact(2).zip(live) {
        assert_eq!(
            i16::from_le_bytes([s[0], s[1]]),
            (v * 32768.).round() as i16
        );
    }
    std::fs::OpenOptions::new()
        .write(true)
        .open(relocated.clone())
        .unwrap()
        .set_len(16384)
        .unwrap();
    assert!(files::load(&relocated).is_err());
}
#[test]
#[ignore = "packaged x64 codecs"]
fn five_formats_reopen_and_measure() {
    let dir = Path::new("target/roundtrip");
    std::fs::create_dir_all(dir).unwrap();
    let p = Arc::new(fixture());
    for fmt in ["wav", "aiff", "flac", "mp3", "ogg"] {
        let path = dir.join(format!("test.{fmt}"));
        let result = export(&path, fmt, p.clone(), None, vec![]).unwrap();
        eprintln!("{result}");
        assert!(result.contains("LUFS-I") && result.contains("dBTP"));
        let (_, clip) = import(&path).unwrap();
        assert!(clip.frames.abs_diff(96000) <= 2304);
        assert!(clip.peaks.len() <= 1024);
        for section in [&clip.pcm[..9600], &clip.pcm[clip.pcm.len() - 9600..]] {
            assert!(section.iter().any(|x| x.abs() > 0.2));
        }
        if !matches!(fmt, "mp3" | "ogg") {
            assert_eq!(clip.frames, 96000);
            assert!(clip
                .pcm
                .iter()
                .zip(p.tracks[0].audio.pcm.iter())
                .all(|(a, b)| (a - b).abs() < 0.00006));
        }
        // Repeat the full import → track → shared delay → export path. The
        // fixed 880 ms tail must be present in an independent decoder too.
        let mut echo = fixture();
        echo.tracks[0].audio = clip;
        echo.mix.tracks.push(TrackMix {
            uid: 5,
            sends: [0., 0.5],
            ..Default::default()
        });
        echo.mix.time = 880.;
        echo.mix.feedback = 0.;
        let path = dir.join(format!("echo.{fmt}"));
        export(&path, fmt, Arc::new(echo), None, vec![]).unwrap();
        let (_, roundtrip) = import(&path).unwrap();
        assert!(roundtrip.frames.abs_diff(138240) <= 2304);
        assert!(roundtrip.pcm[265000..272000].iter().any(|x| x.abs() > 0.05));
    }
}
#[test]
#[ignore = "packaged x64 codecs"]
fn isolated_stems_recombine_before_master_and_keep_shared_tails() {
    let mut p = routed();
    let original = play(p.clone(), 192000);
    p.master = 0.01;
    p.mastering.enabled = true;
    p.mastering.trim = -6.;
    let dir = temp();
    let path = dir.0.join("Extrait.wav");
    export(&path, "stems", Arc::new(p.clone()), None, vec![]).unwrap();
    assert!(export(&path, "stems", Arc::new(p), None, vec![]).is_err());
    let mut sum = vec![0f32; original.len()];
    let mut length = None;
    let mut n = 0;
    for entry in std::fs::read_dir(dir.0.join("Extrait - Pistes")).unwrap() {
        let (name, a) = import(&entry.unwrap().path()).unwrap();
        let frames = *length.get_or_insert(a.frames);
        assert_eq!(frames, a.frames);
        assert!(frames > 192000);
        if name.starts_with("B -") {
            assert!(a.pcm[..84480].iter().all(|x| *x == 0.));
            assert!(a.pcm[192000..].iter().any(|x| x.abs() > 0.01));
        }
        for (s, x) in sum.iter_mut().zip(a.pcm.iter()) {
            *s += x;
        }
        n += 1;
    }
    assert_eq!(n, 4);
    let err = sum
        .iter()
        .zip(original)
        .map(|(a, b)| (a - b).abs())
        .fold(0., f32::max);
    assert!(err < 0.000002, "residual {err}");
}

#[test]
fn meter_reset_does_not_change_master_and_matched_bypass_stays_close() {
    use crate::mastering::MasterSettings;
    let input = fixture().tracks.remove(0).audio.pcm;
    let mut processed = input.as_ref().clone();
    let mut reset = processed.clone();
    let mut reference = processed.clone();
    let settings = MasterSettings {
        enabled: true,
        eq: true,
        mid: 1.,
        multi: true,
        thresholds: [-16.; 3],
        ratio: 1.5,
        limiter: true,
        ceiling: -3.,
        ..Default::default()
    };
    let mut dry = Mastering::new();
    dry.process(&Default::default(), &mut reference);
    let mut wet = Mastering::new();
    wet.process(&settings, &mut processed);
    let mut restart = Mastering::new();
    restart.process(&settings, &mut reset[..80000]);
    restart.reset_meter();
    assert_eq!(restart.readings(), [-120.; 3]);
    restart.process(&settings, &mut reset[80000..]);
    assert!(processed == reset);
    assert!(processed != reference);
    let difference = (dry.readings()[1] - wet.readings()[1]).abs();
    assert!(difference < 1.5, "difference {difference} LU");
}
