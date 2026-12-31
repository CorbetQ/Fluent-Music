use super::*;
use crate::{
    engine::Engine,
    model::{Parameter, Point},
};
use std::io::Cursor;
use std::time::{Duration, Instant};

fn demo() -> Arc<Project> {
    Arc::new(crate::files::parse(br#"{"version":1,"project":{"bars":1,"bpm":300,"master":0.65,"tracks":[{"uid":41,"name":"Left","volume":0.8,"pan":-1,"mute":false,"solo":false,"instrument":"keys","notes":[{"step":0,"pitch":67,"length":8,"velocity":110}]},{"uid":97,"name":"Right","volume":0.8,"pan":1,"mute":false,"solo":false,"instrument":"keys","notes":[{"step":0,"pitch":67,"length":8,"velocity":110}]}]}}"#).unwrap().project)
}
fn fixture(fmt: &str, id: u32, bus: u32, instrument: bool) -> (Slot, PathBuf) {
    let file = format!("test.{fmt}");
    let path = std::env::current_dir().unwrap().join("target").join(&file);
    let host = Host::open(&path, instrument).unwrap();
    (
        Slot {
            id,
            bus,
            instrument,
            name: host.name.clone(),
            file,
            mix: 100,
            enabled: true,
            params: host.params.clone(),
        },
        path,
    )
}
fn node(fmt: &str, id: u32, bus: u32, instrument: bool) -> Node {
    let (slot, path) = fixture(fmt, id, bus, instrument);
    Node::new(slot, Host::open(&path, instrument).unwrap())
}
fn fresh() -> Engine {
    let mut e = Engine::new(48000);
    e.set_project(demo());
    e.set_playing(true);
    e
}

#[test]
fn automation_interpolates_and_rejects_duplicate_and_unbounded_points() {
    let mut p = Parameter {
        id: 7,
        name: "Gain".into(),
        value: 0.33,
        points: vec![],
    };
    assert_eq!(p.at(0.), 0.33);
    p.points = vec![
        Point {
            step: 2,
            value: 0.25,
        },
        Point {
            step: 6,
            value: 0.75,
        },
    ];
    assert!(p.valid());
    assert_eq!(p.at(1.), 0.25);
    assert_eq!(p.at(4.), 0.5);
    assert_eq!(p.at(5.5), 0.6875);
    assert_eq!(p.at(9.), 0.75);
    p.points[1].step = 2;
    assert!(!p.valid());
    p.points[1].step = 1024;
    assert!(!p.valid());
    p.points[1].step = 3;
    p.points[1].value = f64::NAN;
    assert!(!p.valid());
}

#[test]
fn live_delays_exactly_512_frames_and_uses_matching_dry_audio_when_stalled() {
    let mut engine = fresh();
    let (mut router, ctrl) = Router::live(vec![]);
    // Replace the worker with a stalled but still connected queue.
    let (tx, _rx) = mpsc::sync_channel(POOL);
    let (_writer, reader) = mpsc::sync_channel(POOL);
    let Mode::Live(ref mut live) = router.mode else {
        unreachable!()
    };
    live.tx = tx;
    live.rx = reader;
    engine.router = router;
    let mut dry = fresh();
    let mut reference = [0.; SAMPLES * 6];
    dry.render(&mut reference);
    let mut output = [0.; SAMPLES * 10];
    for part in output.chunks_mut(94) {
        engine.render(part);
    }
    assert_eq!(DELAY * FRAMES, 512);
    assert!(output[..1024].iter().all(|x| *x == 0.));
    assert_eq!(output[1024..], reference);
    assert!(ctrl.missed.load(Relaxed) > 0);
}

#[test]
fn stale_and_early_results_never_replace_an_unrelated_block() {
    let (mut router, _ctrl) = Router::live(vec![]);
    let Mode::Live(ref mut live) = router.mode else {
        unreachable!()
    };
    let (tx, _rx) = mpsc::sync_channel(POOL);
    let (writer, reader) = mpsc::sync_channel(POOL);
    live.tx = tx;
    live.rx = reader;
    let mut input = Frame::new();
    input.len = SAMPLES;
    for _ in 0..DELAY {
        live.advance(&mut input);
    }
    live.select_output();
    let mut late = Frame::new();
    late.seq = 0;
    late.sum.fill(0.75);
    writer.send(late).unwrap();
    let mut future = Frame::new();
    future.seq = 2;
    future.sum.fill(0.25);
    writer.send(future).unwrap();
    live.advance(&mut input);
    live.select_output();
    assert_eq!(live.current, SILENCE);
    live.advance(&mut input);
    live.select_output();
    assert_eq!(live.current, [0.25; SAMPLES]);
}

#[test]
#[ignore = "Local Windows x64 fixtures"]
fn x64_fixtures_chains_independent_tracks_master_and_wav_tail() {
    let mut dry = Cursor::new(vec![]);
    crate::wav::render(&mut dry, demo(), None).unwrap();
    let mut out = Cursor::new(vec![]);
    let list = vec![
        fixture("vst3", 1, 41, false),
        fixture("clap", 2, 41, false),
        fixture("clap", 3, 0, false),
    ];
    crate::wav::render_routed(&mut out, demo(), None, list).unwrap();
    let a = &dry.get_ref()[44..];
    let b = &out.get_ref()[44..];
    // PCM quantisation can trim the quieter release earlier. Compare against
    // digital silence after the last stored frame, including the complete tail.
    assert!(a.len() >= b.len() && b.len() >= 38400 * 4);
    let mut padded = b.to_vec();
    padded.resize(a.len(), 0);
    let b = &padded;
    assert!(a.chunks_exact(4).any(|p| p[0] != 0 && p[2] != 0));
    let pcm = |s: &[u8]| i32::from(i16::from_le_bytes(s.try_into().unwrap()));
    for (i, (src, dst)) in a.chunks_exact(2).zip(b.chunks_exact(2)).enumerate() {
        let ratio = if i % 2 == 0 { 8 } else { 2 };
        assert!(
            (pcm(src) - ratio * pcm(dst)).abs() <= ratio / 2,
            "sample {i}"
        );
    }
}
#[test]
#[ignore = "Local Windows x64 fixtures"]
fn x64_fixtures_instruments_receive_sequencer_and_live_notes_and_stop_on_seek() {
    for ext in ["clap", "vst3"] {
        let mut engine = Engine::new(48000);
        engine.set_project(demo());
        engine.router = Router::offline(vec![fixture(ext, 1, 41, true)]).unwrap();
        engine.note_on(0, 69, 100);
        let mut block = [0.; SAMPLES];
        engine.render(&mut block);
        assert!(block.iter().any(|x| x.abs() > 1e-4));
        engine.note_off(0, 69);
        engine.render(&mut block);
        assert_eq!(block, SILENCE);
        engine.set_playing(true);
        engine.render(&mut block);
        assert!(block.iter().step_by(2).any(|x| x.abs() > 1e-4));
        engine.seek(14);
        engine.render(&mut block);
        assert_eq!(block, SILENCE);
        let mut wav = Cursor::new(vec![]);
        crate::wav::render_routed(&mut wav, demo(), None, vec![fixture(ext, 1, 41, true)]).unwrap();
        let data = &wav.get_ref()[44..];
        assert!(data[..19200 * 4]
            .chunks_exact(4)
            .any(|pair| pair[..2] != [0, 0]));
        assert!(data[19200 * 4..]
            .chunks_exact(4)
            .all(|pair| pair[..2] == [0, 0]));
    }
}
#[test]
#[ignore = "Local Windows x64 fixtures"]
fn x64_fixtures_automated_gain_is_audible_in_the_bounce() {
    for fmt in ["clap", "vst3"] {
        let (mut slot, path) = fixture(fmt, 1, 41, false);
        slot.params.iter_mut().find(|p| p.id == 7).unwrap().points =
            vec![Point { step: 1, value: 0. }, Point { step: 3, value: 1. }];
        let mut engine = fresh();
        engine.router = Router::offline(vec![(slot, path)]).unwrap();
        let mut dry = fresh();
        let mut data = [0.; SAMPLES];
        let mut reference = [0.; SAMPLES];
        for _ in 0..80 {
            let start = engine.step();
            engine.render(&mut data);
            dry.render(&mut reference);
            assert!(engine.router.error.is_none());
            // The electric piano is stereo, so compare to the unprocessed
            // signal of each channel individually. The engine splits at steps.
            let boundary = ((start.floor() + 1. - start) * 2400.).round() as usize;
            for i in 0..SAMPLES {
                let step = if i / 2 >= boundary {
                    start.floor() + 1.
                } else {
                    start
                };
                let gain = if i % 2 == 0 {
                    ((step - 1.) / 2.).clamp(0., 1.) as f32
                } else {
                    1.
                };
                assert!(
                    (data[i] - gain * reference[i]).abs() < 0.00001,
                    "{fmt} step {step}, sample {i}"
                );
            }
        }
    }
}
#[test]
#[ignore = "Local Windows x64 fixtures"]
fn x64_fixtures_live_chained_latency_and_alignment() {
    let mut engine = fresh();
    let mut reference = fresh();
    let (router, ctrl) = Router::live(vec![
        node("clap", 1, 41, false),
        node("vst3", 2, 41, false),
        node("clap", 3, 0, false),
    ]);
    engine.router = router;
    let mut data = [0.; SAMPLES];
    let mut dry = [0.; SAMPLES];
    for i in 0..32 {
        for piece in data.chunks_mut(82) {
            engine.render(piece);
        }
        if i < DELAY {
            assert_eq!(data, SILENCE);
        } else {
            reference.render(&mut dry);
            for j in 0..SAMPLES {
                assert_eq!(data[j], dry[j] * if j % 2 == 0 { 0.125 } else { 0.5 });
            }
        }
        // Allow the worker to complete, independently of CI wall-clock scheduling.
        let Mode::Live(live) = &mut engine.router.mode else {
            unreachable!()
        };
        let done = live.completed.clone();
        let deadline = Instant::now() + Duration::from_secs(3);
        while done.load(Relaxed) < i + 1 {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    assert_eq!(ctrl.missed.load(Relaxed), 0);
}

#[test]
#[ignore = "Requires a Windows default WASAPI endpoint and the test plugins. Output is muted."]
fn wasapi_silent_chain() {
    use crate::audio::{Command, Output};
    let out = Output::start();
    let mut p = (*demo()).clone();
    p.master = 0.;
    // Also exercise the full native path under the real device deadline.
    p.mix.groups[0].bus = 1;
    p.mix.buses[0].comp = true;
    p.mix.buses[0].eq = true;
    p.mix.buses[0].mid = -2.;
    p.mix.tracks = p
        .tracks
        .iter()
        .map(|t| crate::mixer::TrackMix {
            uid: t.uid,
            group: 1,
            sends: [0.3, 0.2],
            ..Default::default()
        })
        .collect();
    p.mastering.enabled = true;
    p.mastering.multi = true;
    p.mastering.limiter = true;
    let (router, ctrl) = Router::live(vec![
        node("clap", 1, 41, true),
        node("vst3", 2, 41, false),
        node("clap", 3, 0, false),
    ]);
    out.tx.send(Command::Project(Arc::new(p))).unwrap();
    out.tx.send(Command::Router(router)).unwrap();
    out.tx.send(Command::Play(true)).unwrap();
    let start = Instant::now();
    let mut frames = 0;
    while start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(30));
        for err in out.events.try_iter() {
            assert!(err.is_empty(), "{err}");
        }
        assert_eq!(out.meter.left.load(Relaxed), 0);
        assert_eq!(out.meter.right.load(Relaxed), 0);
        frames = out.meter.rendered.load(Relaxed);
        if frames >= 96000 {
            break;
        }
    }
    let late = ctrl.missed.load(Relaxed);
    println!("WASAPI: {frames} silent frames, {late} late blocks, 128 frames per block");
    assert!(frames >= 96000 && start.elapsed() < Duration::from_secs(3));
    assert!(f64::from_bits(out.meter.step.load(Relaxed)) > 0.);
    assert!(
        u64::from(late) * 128 < frames / 100,
        "Audio deadline missed too frequently."
    );
}

#[test]
#[ignore = "Local Windows x64 fixtures"]
fn x64_fixtures_live_survives_failed_processor_and_offline_refuses_it() {
    let dead = node("vst3", 1, 41, false);
    dead.host.failed.store(true, Relaxed);
    let mut processor = Processor::new(vec![dead, node("clap", 2, 0, false)]);
    let mut frame = Frame::new();
    frame.count = 1;
    frame.len = SAMPLES;
    frame.master = 1.;
    let stem = &mut frame.stems[0];
    stem.uid = 41;
    stem.active = true;
    stem.gain = [1., 1.];
    stem.samples.fill(0.25);
    processor.run(&mut frame, true).unwrap();
    assert_eq!(frame.sum, [0.125; SAMPLES]);
    assert!(processor.run(&mut frame, false).is_err());
}
