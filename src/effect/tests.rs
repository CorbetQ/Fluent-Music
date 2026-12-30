use super::*;
use std::io::ErrorKind;

fn reply(frames: u32, left: f32, right: f32) -> Vec<u8> {
    [
        frames.to_le_bytes(),
        left.to_le_bytes(),
        right.to_le_bytes(),
        0u32.to_le_bytes(),
    ]
    .concat()
}
#[test]
fn exchange_uses_interleaved_little_endian_and_only_valid_frames() {
    let mut samples = [0.5, -0.75, 0.875];
    let mut sent = vec![];
    exchange(
        &mut sent,
        &mut reply(1, 0.25, -0.375).as_slice(),
        &mut samples[..2],
        &[],
        1.,
        &Mutex::default(),
    )
    .unwrap();
    assert_eq!(
        sent,
        [
            1u32.to_le_bytes(),
            0u32.to_le_bytes(),
            0.5f32.to_le_bytes(),
            (-0.75f32).to_le_bytes()
        ]
        .concat()
    );
    assert_eq!(samples, [0.25, -0.375, 0.875]);
}
#[test]
fn exchange_rejects_truncation_wrong_length_and_non_finite_samples() {
    let check = |mut bytes: &[u8]| {
        let mut a = [1., 1.];
        let e = exchange(&mut vec![], &mut bytes, &mut a, &[], 1., &Mutex::default()).unwrap_err();
        assert_eq!(a, [1., 1.]);
        e
    };
    let good = reply(1, 0.5, -0.5);
    for len in 0..good.len() {
        assert_eq!(check(&good[..len]).kind(), ErrorKind::UnexpectedEof);
    }
    for frames in [0, 2, u32::MAX] {
        check(&reply(frames, 0.5, -0.5));
    }
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        check(&reply(1, bad, 0.));
        check(&reply(1, 0., bad));
    }
}
#[test]
fn mix_keeps_the_endpoints_blends_linearly_and_limits_peaks() {
    assert_eq!(mix(0.75, -0.25, 0.), 0.75);
    assert_eq!(mix(0.75, -0.25, 0.25), 0.5);
    assert_eq!(mix(0.75, -0.25, 1.), -0.25);
    assert_eq!(mix(0.5, 2., 0.5), 1.);
    assert_eq!(mix(-0.5, -2., 0.5), -1.);
}
#[test]
fn rejects_stale_bridge_and_unbounded_metadata() {
    assert!(hello(&mut &b"FMFX"[..]).is_err());
    assert!(hello(&mut &b"FM03\xff\xff\xff\xff"[..]).is_err());
    assert!(hello(&mut &b"FM03\0\0\0\0\x01\x01\0\0"[..]).is_err());
}
fn file(ext: &str) -> PathBuf {
    std::env::current_dir()
        .unwrap()
        .join(format!("target/test.{ext}"))
}
fn event(offset: u32, kind: u32, id: u32, value: f64) -> Event {
    Event {
        offset,
        kind,
        id,
        value,
    }
}
#[test]
#[ignore = "Local Windows x64 fixtures"]
fn x64_fixtures_effects_editors_and_synths() {
    assert!(Host::open(&file("missing.clap"), false).is_err());
    for ext in ["clap", "vst3"] {
        for synth in [false, true] {
            let host = Host::open(&file(ext), synth).unwrap();
            assert!(host
                .params
                .iter()
                .any(|p| p.id == 7 && (p.value - 0.5).abs() < 0.0001));
            host.editor(2).unwrap(); // hidden native parent, real plugin view
            host.editor(3).unwrap();
            host.editor(2).unwrap();
            let mut audio = [0.; SAMPLES];
            if synth {
                let note = event(7, 1, 69, 1.);
                let off = event(81, 2, 69, 0.);
                host.process(&mut audio, &[note, off], 1.).unwrap();
                assert!(audio[..14].iter().all(|x| *x == 0.));
                assert!(audio[14..162].iter().any(|x| x.abs() > 1e-4));
                assert!(audio[162..].iter().all(|x| *x == 0.));
                audio.fill(0.);
                host.process(&mut audio, &[note, event(49, 4, 0, 0.)], 1.)
                    .unwrap();
                assert!(audio[98..].iter().all(|x| *x == 0.));
            } else {
                for (i, x) in audio.iter_mut().enumerate() {
                    *x = if i % 2 == 0 { 0.25 } else { -0.5 };
                }
                let original = audio;
                host.process(&mut audio, &[event(17, 3, 7, 0.25)], 1.)
                    .unwrap();
                for i in 0..SAMPLES {
                    assert_eq!(audio[i], original[i] * if i < 34 { 0.5 } else { 0.25 });
                }
                let mut odd = [0.25; 14];
                host.process(&mut odd, &[], 0.5).unwrap();
                assert_eq!(odd, [0.15625; 14]);
            }
            host.editor(3).unwrap();
        }
    }
}
#[test]
#[ignore = "Local Windows x64 fixtures"]
fn x64_fixtures_roundtrip_benchmark() {
    for ext in ["clap", "vst3"] {
        let host = Host::open(&file(ext), false).unwrap();
        let mut timings = vec![];
        for i in 0..220 {
            let mut samples = [0.25; SAMPLES];
            let t = Instant::now();
            host.process(&mut samples, &[], 1.).unwrap();
            if i >= 20 {
                timings.push(t.elapsed().as_micros());
            }
            assert_eq!(samples, [0.125; SAMPLES]);
        }
        timings.sort_unstable();
        println!(
            "{ext} 128 frames IPC + DSP median {} us, p95 {} us",
            timings[99], timings[189]
        );
    }
}
