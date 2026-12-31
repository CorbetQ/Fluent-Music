use super::*;

fn track(uid: u32) -> TrackMix {
    TrackMix {
        uid,
        ..Default::default()
    }
}

fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 0.00001, "{a} ≠ {b}");
}

#[test]
fn defaults_round_trip_and_validate() {
    let mut cfg: MixSettings =
        serde_json::from_str(r#"{"tracks":[{"uid":1}],"feedback":0.2}"#).unwrap();
    assert!(!cfg.active());
    assert_eq!(cfg.tracks[0], track(1));
    assert_eq!(cfg.groups[0].strip.gain, 1.);
    assert_eq!(
        (cfg.reverb, cfg.decay, cfg.delay, cfg.time),
        (0.65, 1.6, 0.55, 320.)
    );
    cfg.validate().unwrap();
    assert_eq!(
        serde_json::from_slice::<MixSettings>(&serde_json::to_vec(&cfg).unwrap()).unwrap(),
        cfg
    );
    cfg.tracks[0].group = 4;
    cfg.groups[3].bus = 2;
    cfg.buses[1].pan = -0.5;
    assert!(cfg.active());
    cfg.tracks.push(track(1));
    assert!(cfg.validate().is_err());
    cfg.tracks.clear();
    cfg.tracks.push(track(0));
    assert!(cfg.validate().is_err());
    cfg.tracks.clear();
    cfg.buses[0].low = f32::NAN;
    assert!(cfg.validate().is_err());
    cfg.buses[0].low = 12.;
    cfg.groups[3].bus = 5;
    assert!(cfg.validate().is_err());
    cfg.groups[3].bus = 0;
    cfg.feedback = 0.901;
    assert!(cfg.validate().is_err());
    cfg.feedback = 0.9;
    cfg.time = 1000.;
    cfg.decay = 5.;
    cfg.validate().unwrap();
}

#[test]
fn neutral_mix_preserves_legacy_tracks_and_headroom() {
    let mut m = Mixer::new();
    let cfg = MixSettings::default();
    for len in [2, 256, 14, 30, 128] {
        let mut out = [10.; SAMPLES];
        m.begin();
        for id in [0, 0, 42] {
            m.track(&cfg, id, 0., &mut [0.75; SAMPLES][..len]);
        }
        m.finish(&cfg, &mut out[..len]);
        assert_eq!(&out[..len], &[2.25; SAMPLES][..len]);
        assert_eq!(m.stem(0), &[1.5; SAMPLES][..len]);
        assert_eq!(m.stem(42), &[0.75; SAMPLES][..len]);
        assert_eq!(m.stem(43), &SILENCE[..len]);
        assert_eq!(m.returns(0), &SILENCE[..len]);
        assert_eq!(&out[len..], &[10.; SAMPLES][len..]);
    }
}

#[test]
fn all_routes_apply_the_correct_balance_and_mutes() {
    let mut cfg = MixSettings::default();
    let mut m = Mixer::new();
    let mut expected = 0.;
    for i in 0..4 {
        cfg.groups[i].strip.gain = (i + 1) as f32 * 0.25;
        cfg.groups[i].bus = (4 - i) as u8;
        cfg.buses[3 - i].gain = (i + 1) as f32 * 0.25;
        let mut t = track(i as u32 + 1);
        t.group = (i + 1) as u8;
        t.bus = (i + 1) as u8; // ignored in favour of the group's assignment
        cfg.tracks.push(t);
        expected += cfg.groups[i].strip.gain * cfg.buses[3 - i].gain;
    }
    let mut direct = track(5);
    direct.bus = 1;
    direct.strip.pan = 1.;
    direct.strip.gain = 0.5;
    cfg.tracks.push(direct);
    cfg.validate().unwrap();
    let mix = |m: &mut Mixer, cfg: &MixSettings| {
        m.begin();
        for id in [5, 4, 3, 2, 1] {
            m.track(cfg, id, 0., &mut [1., 1.]);
        }
        let mut out = [0.; 2];
        m.finish(cfg, &mut out);
        out
    };
    assert_eq!(mix(&mut m, &cfg), [expected, expected + 0.5]);
    assert_eq!(m.stem(1), [0.0625; 2]);
    assert_eq!(m.stem(5), [0., 0.5]);
    cfg.groups[0].strip.mute = true;
    cfg.buses[0].mute = true;
    cfg.groups[1].strip.pan = -1.;
    cfg.buses[1].pan = 1.;
    assert_eq!(mix(&mut m, &cfg), [0.25, 0.5625]);
    assert_eq!(m.stem(1), [0.; 2]);
    assert_eq!(m.stem(5), [0.; 2]);
}

#[test]
fn automated_sends_interpolate_and_follow_route_gain() {
    let mut t = track(7);
    t.sends = [0., 0.5];
    t.curves[0] = vec![Point { step: 2, value: 0. }, Point { step: 6, value: 1. }];
    t.group = 2;
    let mut cfg = MixSettings {
        tracks: vec![t],
        ..Default::default()
    };
    cfg.groups[1].strip.gain = 0.5;
    cfg.validate().unwrap();
    assert!(cfg.active());
    let mut m = Mixer::new();
    for (step, send) in [
        (0., 0.),
        (2., 0.),
        (3.5, 0.375),
        (6., 1.),
        (7., 1.),
        (4., 0.5),
    ] {
        m.begin();
        m.track(&cfg, 7, step, &mut [1., 0.5]);
        assert_eq!(m.sends[0][..2], [send * 0.5, send * 0.25]);
        assert_eq!(m.sends[1][..2], [0.25, 0.125]);
        m.finish(&cfg, &mut [0.; 2]);
    }
    cfg.groups[1].strip.mute = true;
    m.begin();
    m.track(&cfg, 7, 5., &mut [1., 1.]);
    assert_eq!(m.sends, [SILENCE; 2]);
    cfg.tracks[0].curves[0][1].step = 2;
    assert!(cfg.validate().is_err());
    cfg.tracks[0].curves[0].clear();
    cfg.tracks[0].sends[0] = f32::INFINITY;
    assert!(cfg.validate().is_err());
}

#[test]
fn stereo_delay_preserves_offsets_feedback_and_tail_without_tracks() {
    for (ms, frames) in [(30., 1440), (1000., 48_000)] {
        let mut t = track(7);
        t.sends[1] = 1.;
        let cfg = MixSettings {
            tracks: vec![t],
            time: ms,
            feedback: 0.25,
            delay: 0.5,
            ..Default::default()
        };
        let mut m = Mixer::new();
        let mut start = 0;
        for n in [1, 41, 128, 63, 97].into_iter().cycle() {
            m.begin();
            if start == 0 {
                m.track(&cfg, 7, 0., &mut [1., -0.5]);
            }
            let mut out = SILENCE;
            m.finish(&cfg, &mut out[..n * 2]);
            assert_eq!(m.returns(1).len(), n * 2);
            for (j, pair) in m.returns(1).chunks_exact(2).enumerate() {
                let expected = match start + j {
                    f if f == frames => 0.5,
                    f if f == 2 * frames => 0.125,
                    _ => 0.,
                };
                assert_eq!(pair, [expected, -0.5 * expected]);
                if start > 0 {
                    assert_eq!(pair, &out[2 * j..2 * j + 2]);
                }
            }
            start += n;
            if start > 2 * frames {
                break;
            }
        }
        m.reset();
        for _ in 0..400 {
            m.begin();
            let mut out = SILENCE;
            m.finish(&cfg, &mut out);
            assert_eq!(out, SILENCE);
        }
    }
}

#[test]
fn stem_sum_matches_mix_including_both_returns_and_decay() {
    let mut t = track(8);
    t.sends = [0.8, 0.9];
    t.strip.eq = true;
    t.strip.high = -6.;
    t.strip.comp = true;
    t.group = 1;
    let mut direct = track(9);
    direct.bus = 3;
    let mut cfg = MixSettings {
        tracks: vec![t, direct],
        time: 30.,
        decay: 0.3,
        ..Default::default()
    };
    cfg.groups[0].bus = 3;
    cfg.groups[0].strip.pan = 0.4;
    cfg.buses[2].gain = 0.8;
    cfg.buses[2].pan = -0.1;
    let mut m = Mixer::new();
    let mut reverb = [0.; 2];
    let mut delay = 0.;
    let mut late = 0.;
    let mut decorrelated = false;
    for n in 0..500 {
        let mut impulse = SILENCE;
        if n == 0 {
            impulse[0] = 1.;
        }
        m.begin();
        m.track(&cfg, 8, 0., &mut impulse);
        m.track(&cfg, 9, 0., &mut [0.1; SAMPLES]);
        m.track(&cfg, 10, 0., &mut [-0.05; SAMPLES]);
        let mut out = SILENCE;
        m.finish(&cfg, &mut out);
        for (i, &sample) in out.iter().enumerate() {
            let (r, d) = (m.returns(0)[i], m.returns(1)[i]);
            close(sample, m.stem(8)[i] + m.stem(9)[i] + m.stem(10)[i] + r + d);
            reverb[i % 2] += r.abs();
            delay += d.abs();
            if n > 400 {
                late += r.abs();
            }
            if i % 2 == 1 && r != m.returns(0)[i - 1] {
                decorrelated = true;
            }
        }
    }
    assert!(delay > 0.01 && reverb.iter().all(|&x| x > 0.01));
    assert!(late < 0.0001 && decorrelated);
    m.reset();
    m.begin();
    let mut out = SILENCE;
    m.finish(&cfg, &mut out);
    assert_eq!(out, SILENCE);
}

#[test]
fn stereo_compression_is_linked_and_applied_to_the_shared_bus_only() {
    let mut a = track(1);
    a.bus = 3;
    let mut b = track(2);
    b.group = 1;
    let mut cfg = MixSettings {
        tracks: vec![a, b],
        ..Default::default()
    };
    cfg.groups[0].bus = 3;
    cfg.buses[2].comp = true;
    cfg.buses[2].threshold = -20.;
    cfg.buses[2].ratio = 4.;
    let mut m = Mixer::new();
    let mut out = SILENCE;
    for _ in 0..60 {
        m.begin();
        for uid in 1..=2 {
            let mut audio = [0.5; SAMPLES];
            for pair in audio.chunks_exact_mut(2) {
                pair[1] = -0.125;
            }
            m.track(&cfg, uid, 0., &mut audio);
        }
        m.finish(&cfg, &mut out);
    }
    assert_eq!(&m.stem(1)[..2], &[0.5, -0.125]);
    close(out[0], 10f32.powf(-15. / 20.));
    close(out[1], out[0] * -0.25);
}

#[test]
fn eq_boost_and_cut_match_band_frequencies_and_reset_cleanly() {
    for (hz, db) in [
        (0., [6., 0., 0.]),
        (1000., [0., -6., 0.]),
        (24_000., [0., 0., 6.]),
    ] {
        let strip = Strip {
            eq: true,
            low: db[0],
            mid: db[1],
            high: db[2],
            ..Default::default()
        };
        let mut channel = Channel::default();
        let mut phase = 0f64;
        let mut last = SILENCE;
        for _ in 0..25 {
            for frame in last.chunks_exact_mut(2) {
                frame[0] = phase.cos() as f32;
                phase += std::f64::consts::TAU * hz / RATE as f64;
            }
            channel.run(&strip, &mut last);
        }
        close(last[0], 10f32.powf(db.iter().sum::<f32>() / 20.));
        assert!(last.chunks_exact(2).all(|p| p[1] == 0.));
        let mut silent = SILENCE;
        channel.run(&Strip::default(), &mut silent);
        channel.run(&strip, &mut silent);
        assert_eq!(silent, SILENCE);
    }
}
