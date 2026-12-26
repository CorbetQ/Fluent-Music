use super::*;
use std::io::ErrorKind;
use std::path::PathBuf;

fn mock_host() -> (Host, Receiver<Block>, SyncSender<Block>) {
    let (tx, requests) = mpsc::sync_channel(DELAY * 2);
    let (replies, rx) = mpsc::sync_channel(DELAY * 2);
    let host = Host {
        name: "test".into(),
        tx,
        rx,
        health: Arc::default(),
        _lifetime: mpsc::channel().0,
    };
    (host, requests, replies)
}

// Exact binary fractions. Vary both channel and block so a swap or stale
// response cannot pass simply because all the test data is identical.
fn signal(id: usize) -> [f32; SAMPLES] {
    std::array::from_fn(|i| {
        let value = (1 + (id * 17 + i) % 61) as f32 / 64.0;
        if i % 2 == 0 {
            value
        } else {
            -value
        }
    })
}

fn half(id: usize) -> Block {
    Block {
        id: id as u64,
        samples: signal(id).map(|v| v * 0.5),
        ..EMPTY
    }
}

fn reply(frames: u32, l: f32, r: f32) -> Vec<u8> {
    [frames.to_le_bytes(), l.to_le_bytes(), r.to_le_bytes()].concat()
}

#[test]
fn exchange_uses_interleaved_little_endian_and_only_valid_frames() {
    let mut packet = Block { count: 2, ..EMPTY };
    packet.samples[..3].copy_from_slice(&[0.5, -0.75, 0.875]);
    let mut sent = Vec::new();
    exchange(
        &mut sent,
        &mut reply(1, 0.25, -0.375).as_slice(),
        &mut packet,
    )
    .unwrap();
    assert_eq!(sent, reply(1, 0.5, -0.75));
    assert_eq!(&packet.samples[..3], &[0.25, -0.375, 0.875]);
}

#[test]
fn exchange_rejects_truncation_wrong_length_and_non_finite_samples() {
    let check = |mut bytes: &[u8]| {
        let mut packet = Block { count: 2, ..EMPTY };
        exchange(&mut Vec::new(), &mut bytes, &mut packet).unwrap_err()
    };
    let good = reply(1, 0.5, -0.5);
    for len in 0..good.len() {
        assert_eq!(check(&good[..len]).kind(), ErrorKind::UnexpectedEof);
    }
    for frames in [0, 2, u32::MAX] {
        check(&reply(frames, 0.5, -0.5));
    }
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        check(&reply(1, bad, 0.0));
        check(&reply(1, 0.0, bad));
    }
}

#[test]
fn mix_keeps_the_endpoints_blends_linearly_and_limits_peaks() {
    assert_eq!(mix(0.75, -0.25, 0.0), 0.75);
    assert_eq!(mix(0.75, -0.25, 0.25), 0.5);
    assert_eq!(mix(0.75, -0.25, 1.0), -0.25);
    assert_eq!(mix(0.5, 2.0, 0.5), 1.0);
    assert_eq!(mix(-0.5, -2.0, 0.5), -1.0);
}

#[test]
fn offline_mix_includes_a_partial_last_block_without_padding() {
    let (host, requests, replies) = mock_host();
    let mut audio = [signal(0).as_slice(), &signal(1)[..34]].concat();
    let original = audio.clone();
    assert!(replies.try_send(half(0)).is_ok());
    assert!(replies
        .try_send(Block {
            count: 34,
            ..half(1)
        })
        .is_ok());
    host.offline(&mut audio, 0.25).unwrap();
    for (i, chunk) in original.chunks(SAMPLES).enumerate() {
        let request = requests.try_recv().unwrap();
        assert_eq!(request.count, chunk.len());
        assert_eq!(&request.samples[..request.count], chunk, "block {i}");
    }
    assert!(matches!(requests.try_recv(), Err(TryRecvError::Empty)));
    assert_eq!(
        audio,
        original.into_iter().map(|x| x * 0.875).collect::<Vec<_>>()
    );
}

#[test]
fn offline_fails_instead_of_exporting_dry_audio_after_disconnect() {
    let (host, _requests, replies) = mock_host();
    drop(replies);
    assert!(host.offline(&mut signal(0), 1.0).is_err());
}

#[test]
fn live_aligns_the_wet_mix_across_irregular_callback_boundaries() {
    let (host, requests, replies) = mock_host();
    let mut live = Live::new(host, 0.5);
    assert!(replies.try_send(half(0)).is_ok());
    assert!(replies.try_send(half(1)).is_ok());
    let mut audio: Vec<_> = (0..DELAY + 1).flat_map(signal).chain([0.0; 6]).collect();
    for chunk in audio.chunks_mut(146) {
        live.render(chunk);
    }
    let latency = DELAY * SAMPLES;
    assert_eq!(latency / 2, 1024);
    assert!(audio[..latency].iter().all(|v| *v == 0.0));
    assert_eq!(
        &audio[latency..latency + SAMPLES],
        &signal(0).map(|v| v * 0.75)
    );
    assert_eq!(
        &audio[latency + SAMPLES..],
        &signal(1).map(|v| v * 0.75)[..6]
    );
    for id in 0..=DELAY {
        let request = requests.try_recv().unwrap();
        assert_eq!(request.id, id as u64);
        assert_eq!(request.samples, signal(id));
    }
    assert_eq!(live.host.health.missed.load(Relaxed), 0);
}

#[test]
fn late_reply_is_discarded_and_future_reply_waits_for_its_matching_block() {
    let (host, _requests, replies) = mock_host();
    let mut live = Live::new(host, 1.0);
    let mut render = |id| {
        let mut audio = signal(id);
        live.render(&mut audio);
        audio
    };
    for id in 0..DELAY {
        assert_eq!(render(id), [0.0; SAMPLES]);
    }
    // The decision for block zero was made at the end of startup.
    assert!(replies.try_send(half(0)).is_ok());
    assert!(replies.try_send(half(1)).is_ok());
    assert_eq!(render(DELAY), signal(0));
    assert!(replies.try_send(half(3)).is_ok());
    assert_eq!(render(DELAY + 1), half(1).samples);
    assert_eq!(render(DELAY + 2), signal(2));
    // Avoid ending the last render on the next decision boundary.
    let mut tail = [0.0; 20];
    live.render(&mut tail);
    assert_eq!(&tail, &half(3).samples[..20]);
    assert_eq!(live.host.health.missed.load(Relaxed), 2);
    assert!(!live.host.health.failed.load(Relaxed));
}

#[test]
fn disconnected_live_worker_reports_failure_and_still_preserves_alignment() {
    let (host, _requests, replies) = mock_host();
    drop(replies);
    let mut live = Live::new(host, 1.0);
    for id in 0..DELAY {
        live.render(&mut signal(id));
    }
    let mut output = signal(DELAY);
    live.render(&mut output);
    assert_eq!(output, signal(0));
    assert!(live.host.health.failed.load(Relaxed));
}

#[test]
#[ignore = "Requires FLUENT_TEST_BRIDGE and target/test.clap + target/test.vst3 built for Windows x64"]
fn x64_fixtures_render_pcm_wav() {
    let exe = PathBuf::from(std::env::var_os("FLUENT_TEST_BRIDGE").unwrap());
    let target = std::env::current_dir().unwrap().join("target");
    let doc=crate::files::parse(br#"{"version":1,"project":{"bars":1,"bpm":188,"master":0.8,"tracks":[{"name":"Test","volume":0.8,"pan":-0.1,"mute":false,"solo":false,"instrument":"keys","notes":[{"step":0,"pitch":67,"length":4,"velocity":110}]}]}}"#).unwrap();
    let project = Arc::new(doc.project);
    let mut dry = std::io::Cursor::new(Vec::new());
    crate::wav::render(&mut dry, project.clone(), None).unwrap();
    let dry = dry.into_inner();
    assert!(dry[44..].iter().any(|&v| v != 0));
    for ext in ["clap", "vst3"] {
        let host = Host::start(&exe, &target.join(format!("test.{ext}"))).unwrap();
        let mut wet = std::io::Cursor::new(Vec::new());
        crate::wav::render_with_effect(&mut wet, project.clone(), None, |samples| {
            host.offline(samples, 1.)
        })
        .unwrap();
        let wet = wet.into_inner();
        assert_eq!(&dry[..44], &wet[..44]);
        let pcm = |s: &[u8]| i32::from(i16::from_le_bytes(s.try_into().unwrap()));
        for (src, dst) in dry[44..].chunks_exact(2).zip(wet[44..].chunks_exact(2)) {
            assert!((pcm(src) - 2 * pcm(dst)).abs() <= 1, "{ext} incorrect gain");
        }
    }
}

#[test]
#[ignore = "Requires FLUENT_TEST_BRIDGE and target/test.clap + target/test.vst3 built for Windows x64"]
fn x64_fixtures_offline_and_live() {
    let bridge = PathBuf::from(std::env::var_os("FLUENT_TEST_BRIDGE").expect("FLUENT_TEST_BRIDGE"));
    let target = std::env::current_dir().unwrap().join("target");
    assert!(bridge.is_file(), "Missing helper: {}", bridge.display());
    let missing = target.join(format!("missing-{}.clap", std::process::id()));
    assert!(!missing.exists());
    assert!(Host::start(&bridge, &missing).is_err());
    for ext in ["clap", "vst3"] {
        let fixture = target.join(format!("test.{ext}"));
        let host =
            Host::start(&bridge, &fixture).unwrap_or_else(|e| panic!("{}: {e}", fixture.display()));
        assert!(!host.name.is_empty());
        let mut audio: Vec<_> = (0..3).flat_map(signal).take(2 * SAMPLES + 14).collect();
        let expected = audio.iter().map(|v| v * 0.875).collect::<Vec<_>>();
        host.offline(&mut audio, 0.25).unwrap();
        assert_eq!(audio, expected, "{ext} offline");

        let health = host.health.clone();
        let baseline = health.processed.load(Relaxed);
        let mut live = Live::new(host, 0.5);
        for id in 0..DELAY + 4 {
            let mut block = signal(id);
            for callback in block.chunks_mut(94) {
                live.render(callback);
            }
            let expected = if id < DELAY {
                [0.0; SAMPLES]
            } else {
                signal(id - DELAY).map(|x| 0.75 * x)
            };
            assert_eq!(block, expected, "{ext} live block {id}");
            // The test clock waits outside render. A fixed sub-millisecond sleep
            // would conflate Windows scheduler jitter with audio correctness.
            let deadline = Instant::now() + Duration::from_secs(5);
            while health.processed.load(Relaxed) < baseline + id as u32 + 1 {
                assert!(!health.failed.load(Relaxed), "{ext} helper failed");
                assert!(Instant::now() < deadline, "{ext} timeout for block {id}");
                thread::sleep(Duration::from_millis(2));
            }
        }
        assert_eq!(health.missed.load(Relaxed), 0);
        assert!(!health.failed.load(Relaxed));
    }
}
