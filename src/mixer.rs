//! Stereo, 48 kHz. A block flows through track → optional group → optional
//! bus → sum. The master fader, master effects and limiter belong to the caller.
//! Shared returns are 100% wet and continue to render during silent blocks.

use crate::model::Point;
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

const RATE: usize = 48_000;
const TRACKS: usize = 32;
const SAMPLES: usize = 128 * 2;
type Block = [f32; SAMPLES];
const SILENCE: Block = [0.; SAMPLES];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MixSettings {
    pub tracks: Vec<TrackMix>,
    pub groups: [Group; 4],
    pub buses: [Strip; 4],
    pub reverb: f32,
    pub decay: f32,
    pub delay: f32,
    pub time: f32,
    pub feedback: f32,
}

impl Default for MixSettings {
    fn default() -> Self {
        Self {
            tracks: Vec::new(),
            groups: Default::default(),
            buses: Default::default(),
            reverb: 0.65,
            decay: 1.6,
            delay: 0.55,
            time: 320.,
            feedback: 0.35,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct TrackMix {
    pub uid: u32,
    pub group: u8,
    pub bus: u8,
    pub strip: Strip,
    pub sends: [f32; 2],
    pub curves: [Vec<Point>; 2],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Group {
    pub bus: u8,
    pub strip: Strip,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Strip {
    pub gain: f32,
    pub pan: f32,
    pub mute: bool,
    pub eq: bool,
    pub low: f32,
    pub mid: f32,
    pub high: f32,
    pub comp: bool,
    pub threshold: f32,
    pub ratio: f32,
}

impl Default for Strip {
    fn default() -> Self {
        Self {
            gain: 1.,
            pan: 0.,
            mute: false,
            eq: false,
            low: 0.,
            mid: 0.,
            high: 0.,
            comp: false,
            threshold: -18.,
            ratio: 4.,
        }
    }
}

impl Strip {
    fn valid(&self) -> bool {
        (0.0..=1.5).contains(&self.gain)
            && (-1.0..=1.0).contains(&self.pan)
            && [self.low, self.mid, self.high]
                .iter()
                .all(|v| (-12.0..=12.0).contains(v))
            && (-60.0..=0.0).contains(&self.threshold)
            && (1.0..=20.0).contains(&self.ratio)
    }

    fn active(&self) -> bool {
        self.mute
            || self.gain != 1.
            || self.pan != 0.
            || (self.eq && [self.low, self.mid, self.high] != [0.; 3])
            || (self.comp && self.ratio > 1.)
    }

    // Stereo balance. The track's musical pan law was already applied upstream.
    // Centre is exactly unity at each stage, even through multiple submixes.
    fn gains(&self) -> [f32; 2] {
        if self.mute {
            return [0.; 2];
        }
        let pan = self.pan.clamp(-1., 1.);
        [
            self.gain * (1. - pan.max(0.)).sqrt(),
            self.gain * (1. + pan.min(0.)).sqrt(),
        ]
    }
}

impl MixSettings {
    pub fn validate(&self) -> Result<(), String> {
        if !(0.0..=1.5).contains(&self.reverb)
            || !(0.1..=5.0).contains(&self.decay)
            || !(0.0..=1.5).contains(&self.delay)
            || !(30.0..=1000.0).contains(&self.time)
            || !(0.0..=0.9).contains(&self.feedback)
        {
            return Err("Réglage de réverbération ou de délai hors plage.".into());
        }
        if !self.groups.iter().all(|g| g.bus <= 4 && g.strip.valid())
            || !self.buses.iter().all(Strip::valid)
        {
            return Err("Réglage de groupe ou de bus invalide.".into());
        }
        if self.tracks.len() > TRACKS {
            return Err("Le mixeur accepte 32 pistes.".into());
        }
        for (i, t) in self.tracks.iter().enumerate() {
            if t.uid == 0
                || self.tracks[..i].iter().any(|other| other.uid == t.uid)
                || t.group > 4
                || t.bus > 4
                || !t.strip.valid()
            {
                return Err("Identifiant ou routage de piste invalide dans le mixeur.".into());
            }
            if !t.sends.iter().all(|v| (0.0..=1.0).contains(v))
                || t.curves.iter().any(|points| {
                    points.len() > 1024
                        || points
                            .iter()
                            .any(|p| p.step >= 1024 || !(0.0..=1.0).contains(&p.value))
                        || points.windows(2).any(|p| p[0].step >= p[1].step)
                })
            {
                return Err("Niveau ou automatisation de départ invalide.".into());
            }
        }
        Ok(())
    }

    /// True if at least one configured signal path can change the sound.
    /// This describes the configuration, independently of any tail in memory.
    pub fn active(&self) -> bool {
        self.tracks.iter().any(|track| {
            let (group, bus) = self.route(track);
            track.strip.active()
                || group.is_some_and(|i| self.groups[i].strip.active())
                || bus.is_some_and(|i| self.buses[i].active())
                || [self.reverb, self.delay]
                    .iter()
                    .enumerate()
                    .any(|(i, level)| {
                        *level > 0.
                            && if track.curves[i].is_empty() {
                                track.sends[i] > 0.
                            } else {
                                track.curves[i].iter().any(|p| p.value > 0.)
                            }
                    })
        })
    }

    fn route(&self, t: &TrackMix) -> (Option<usize>, Option<usize>) {
        let index = |v: u8| (v as usize).checked_sub(1).filter(|&i| i < 4);
        let group = index(t.group);
        let bus = index(group.map_or(t.bus, |i| self.groups[i].bus));
        (group, bus)
    }
}

// Each band uses a transposed direct form II biquad, with double-precision
// state for the low shelf. Coefficients change only when its gain changes.
#[derive(Default)]
struct Band {
    db: f32,
    coeff: [f64; 5],
    state: [[f64; 2]; 2],
}

impl Band {
    fn tune(&mut self, band: usize, db: f32) {
        self.db = db;
        if db == 0. {
            self.state = [[0.; 2]; 2];
            return;
        }
        // Audio EQ Cookbook: unit-slope shelves at 160 Hz / 6 kHz,
        // peaking midrange at 1 kHz, Q = 1/sqrt(2).
        let hz = [160., 1000., 6000.][band];
        let (sin, cos) = (std::f64::consts::TAU * hz / RATE as f64).sin_cos();
        let a = 10f64.powf(f64::from(db) / 40.);
        let alpha = sin * std::f64::consts::FRAC_1_SQRT_2;
        let beta = 2. * a.sqrt() * alpha;
        let (p, m) = (a + 1., a - 1.);
        let [b0, b1, b2, a0, a1, a2] = match band {
            0 => [
                a * (p - m * cos + beta),
                2. * a * (m - p * cos),
                a * (p - m * cos - beta),
                p + m * cos + beta,
                -2. * (m + p * cos),
                p + m * cos - beta,
            ],
            1 => [
                1. + alpha * a,
                -2. * cos,
                1. - alpha * a,
                1. + alpha / a,
                -2. * cos,
                1. - alpha / a,
            ],
            _ => [
                a * (p + m * cos + beta),
                -2. * a * (m + p * cos),
                a * (p + m * cos - beta),
                p - m * cos + beta,
                2. * (m - p * cos),
                p - m * cos - beta,
            ],
        };
        self.coeff = [b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0];
    }

    fn process(&mut self, band: usize, db: f32, data: &mut [f32]) {
        if db != self.db {
            self.tune(band, db);
        }
        if db == 0. {
            return;
        }
        let [b0, b1, b2, a1, a2] = self.coeff;
        for (i, sample) in data.iter_mut().enumerate() {
            let z = &mut self.state[i % 2];
            let x = f64::from(*sample);
            let y = b0 * x + z[0];
            z[0] = b1 * x - a1 * y + z[1];
            z[1] = b2 * x - a2 * y;
            *sample = y as f32;
        }
        for z in self.state.iter_mut().flatten() {
            if z.abs() < 1e-24 {
                *z = 0.;
            }
        }
    }
}

#[derive(Default)]
struct Channel {
    eq: [Band; 3],
    peak: f32,
}

impl Channel {
    fn run(&mut self, s: &Strip, audio: &mut [f32]) {
        if s.mute {
            audio.fill(0.);
            *self = Self::default();
            return;
        }
        for (i, db) in [s.low, s.mid, s.high].into_iter().enumerate() {
            self.eq[i].process(i, if s.eq { db } else { 0. }, audio);
        }
        if s.comp && s.ratio > 1. {
            // Stereo-linked peak detector, 5 ms attack and 100 ms release.
            // 1 - exp(-1 / (seconds * 48000)) for each smoothing coefficient.
            let threshold = 10f32.powf(s.threshold / 20.);
            let exponent = 1. - 1. / s.ratio;
            for frame in audio.chunks_exact_mut(2) {
                let peak = frame[0].abs().max(frame[1].abs());
                let rate = if peak > self.peak {
                    0.004158
                } else {
                    0.00020831
                };
                self.peak += rate * (peak - self.peak);
                if self.peak > threshold {
                    let g = (threshold / self.peak).powf(exponent);
                    frame[0] *= g;
                    frame[1] *= g;
                }
            }
            if self.peak < 1e-20 {
                self.peak = 0.;
            }
        } else {
            self.peak = 0.;
        }
        if s.gain != 1. || s.pan != 0. {
            let balance = s.gains();
            for (i, x) in audio.iter_mut().enumerate() {
                *x *= balance[i % 2];
            }
        }
    }
}

fn flush_tiny(x: f32) -> f32 {
    if x.abs() < 1e-20 {
        0.
    } else {
        x
    }
}

struct Delay {
    line: Box<[[f32; 2]]>,
    head: usize,
    current: usize,
    next: usize,
    fade: usize,
}

impl Delay {
    fn new() -> Self {
        Self {
            line: vec![[0.; 2]; RATE].into_boxed_slice(),
            head: 0,
            current: 0,
            next: 0,
            fade: 0,
        }
    }

    fn reset(&mut self) {
        self.line.fill([0.; 2]);
        self.current = 0;
        self.fade = 0;
        self.head = 0;
    }

    fn run(&mut self, cfg: &MixSettings, audio: &mut [f32]) {
        // Crossfade taps over 20 ms if the user moves the time control.
        // Both readers see the same history, including at the one-second limit.
        const FADE: usize = RATE / 50;
        let target = ((cfg.time * 48.).round() as usize).clamp(1, RATE);
        if self.current == 0 {
            self.current = target;
        }
        for frame in audio.chunks_exact_mut(2) {
            if self.current != target && self.fade == 0 {
                self.next = target;
                self.fade = FADE;
            }
            let mut wet = self.line[(self.head + RATE - self.current) % RATE];
            if self.fade > 0 {
                let new = self.line[(self.head + RATE - self.next) % RATE];
                let t = 1. - self.fade as f32 / FADE as f32;
                for ch in 0..2 {
                    wet[ch] += (new[ch] - wet[ch]) * t;
                }
                self.fade -= 1;
                if self.fade == 0 {
                    self.current = self.next;
                }
            }
            for ch in 0..2 {
                self.line[self.head][ch] = flush_tiny(frame[ch] + cfg.feedback * wet[ch]);
                frame[ch] = cfg.delay * wet[ch];
            }
            self.head = (self.head + 1) % RATE;
        }
    }
}

struct Line {
    samples: Box<[f32]>,
    head: usize,
}

impl Line {
    fn new(size: usize) -> Self {
        Self {
            samples: vec![0.; size].into_boxed_slice(),
            head: 0,
        }
    }
    fn reset(&mut self) {
        self.samples.fill(0.);
        self.head = 0;
    }
    fn read(&self) -> f32 {
        self.samples[self.head]
    }
    fn write(&mut self, value: f32) {
        self.samples[self.head] = flush_tiny(value);
        self.head += 1;
        if self.head == self.samples.len() {
            self.head = 0;
        }
    }
    fn diffuse(&mut self, input: f32) -> f32 {
        // Short all-pass diffusion before the feedback network.
        let y = self.read() - 0.6 * input;
        self.write(input + 0.6 * y);
        y
    }
}

// Different path lengths decorrelate reflections between the two ears.
// The orthonormal Hadamard matrix spreads feedback without adding energy.
struct Reverb {
    diffuser: [Line; 4],
    lines: [Line; 8],
    damped: [f32; 8],
    gain: [f32; 8],
    decay: f32,
}

impl Reverb {
    fn new() -> Self {
        Self {
            diffuser: [137, 179, 379, 433].map(Line::new),
            lines: [997, 1187, 1373, 1553, 1747, 2017, 2269, 2503].map(Line::new),
            damped: [0.; 8],
            gain: [0.; 8],
            decay: 0.,
        }
    }

    fn reset(&mut self) {
        for line in self.diffuser.iter_mut().chain(&mut self.lines) {
            line.reset();
        }
        self.damped = [0.; 8];
    }

    fn run(&mut self, cfg: &MixSettings, audio: &mut [f32]) {
        if self.decay != cfg.decay {
            self.decay = cfg.decay;
            for (g, line) in self.gain.iter_mut().zip(&self.lines) {
                // Low frequencies lose 60 dB after the requested decay time.
                let length = line.samples.len() as f32 / RATE as f32;
                *g = 10f32.powf(-3. * length / self.decay) / 8f32.sqrt();
            }
        }
        for frame in audio.chunks_exact_mut(2) {
            let l = self.diffuser[0].diffuse(frame[0]);
            let r = self.diffuser[1].diffuse(frame[1]);
            let l = self.diffuser[2].diffuse(l) * 0.5;
            let r = self.diffuser[3].diffuse(r) * 0.5;
            let input = [l, r, -r, l, -l, r, r, l];
            let mut feedback = [0.; 8];
            let mut out = [0.; 2];
            for (i, line) in self.lines.iter().enumerate() {
                let tap = line.read();
                out[i % 2] += tap;
                self.damped[i] = flush_tiny(0.65 * tap + 0.35 * self.damped[i]);
                feedback[i] = self.damped[i] * self.gain[i];
            }
            for stride in [1, 2, 4] {
                for chunk in feedback.chunks_exact_mut(2 * stride) {
                    for i in 0..stride {
                        let (x, y) = (chunk[i], chunk[i + stride]);
                        chunk[i] = x + y;
                        chunk[i + stride] = x - y;
                    }
                }
            }
            for i in 0..8 {
                self.lines[i].write(input[i] + feedback[i]);
            }
            frame[0] = out[0] * (cfg.reverb * 0.5);
            frame[1] = out[1] * (cfg.reverb * 0.5);
        }
    }
}

fn send_at(track: &TrackMix, send: usize, step: f64) -> f32 {
    let points = &track.curves[send];
    let n = points.partition_point(|p| f64::from(p.step) <= step);
    if n == 0 {
        return points.first().map_or(track.sends[send], |p| p.value as f32);
    }
    let a = &points[n - 1];
    let Some(b) = points.get(n) else {
        return a.value as f32;
    };
    let f = (step - f64::from(a.step)) / f64::from(b.step - a.step);
    (a.value + (b.value - a.value) * f) as f32
}

struct TrackState {
    uid: Option<u32>,
    seen: bool,
    channel: Channel,
    stem: Block,
}

impl TrackState {
    fn new() -> Self {
        Self {
            uid: None,
            seen: false,
            channel: Channel::default(),
            stem: SILENCE,
        }
    }

    fn send(&self, track: &TrackMix, positions: &[f64], returns: &mut [Block; 2], len: usize) {
        for (send, dest) in returns.iter_mut().enumerate() {
            if track.curves[send].is_empty() && track.sends[send] == 0. {
                continue;
            }
            for (i, &step) in positions.iter().take(len / 2).enumerate() {
                let level = send_at(track, send, step);
                dest[2 * i] += self.stem[2 * i] * level;
                dest[2 * i + 1] += self.stem[2 * i + 1] * level;
            }
        }
    }
}

fn add(dest: &mut [f32], source: &[f32]) {
    for (d, s) in dest.iter_mut().zip(source) {
        *d += *s;
    }
}

struct Submix {
    sum: Block,
    channel: Channel,
}

impl Default for Submix {
    fn default() -> Self {
        Self {
            sum: SILENCE,
            channel: Channel::default(),
        }
    }
}

pub struct Mixer {
    tracks: Box<[TrackState]>,
    groups: [Submix; 4],
    buses: [Submix; 4],
    direct: Block,
    sends: [Block; 2],
    reverb: Reverb,
    delay: Delay,
    len: usize,
}

impl Mixer {
    pub fn new() -> Self {
        Self {
            tracks: (0..TRACKS).map(|_| TrackState::new()).collect(),
            groups: Default::default(),
            buses: Default::default(),
            direct: SILENCE,
            sends: [SILENCE; 2],
            reverb: Reverb::new(),
            delay: Delay::new(),
            len: 0,
        }
    }

    /// Clear DSP memory after an explicit transport reset, never between
    /// successive blocks or when entering the export's silent tail.
    pub fn reset(&mut self) {
        self.begin();
        for t in &mut self.tracks {
            *t = TrackState::new();
        }
        for route in self.groups.iter_mut().chain(&mut self.buses) {
            route.channel = Channel::default();
        }
        self.delay.reset();
        self.reverb.reset();
    }

    pub fn begin(&mut self) {
        self.len = 0;
        self.direct.fill(0.);
        for t in &mut self.tracks {
            t.seen = false;
        }
        for route in self.groups.iter_mut().chain(&mut self.buses) {
            route.sum.fill(0.);
        }
        for send in &mut self.sends {
            send.fill(0.);
        }
    }

    /// Accept one already panned, interleaved stereo track per block. Persistent
    /// channel state follows track UIDs when the user changes track order.
    #[cfg(test)]
    pub fn track(&mut self, cfg: &MixSettings, uid: u32, step: f64, audio: &mut [f32]) {
        self.track_timed(cfg, uid, &[step; 128], audio)
    }
    pub fn track_timed(
        &mut self,
        cfg: &MixSettings,
        uid: u32,
        positions: &[f64],
        audio: &mut [f32],
    ) {
        let len = audio.len();
        assert!(len <= SAMPLES && len % 2 == 0);
        if len == 0 {
            return;
        }
        let position = self
            .tracks
            .iter()
            .position(|t| t.uid == Some(uid))
            .or_else(|| self.tracks.iter().position(|t| t.uid.is_none()))
            .or_else(|| {
                self.tracks.iter().position(|t| {
                    !t.seen && !cfg.tracks.iter().any(|config| Some(config.uid) == t.uid)
                })
            })
            .or_else(|| self.tracks.iter().position(|t| !t.seen))
            .expect("Le bloc contient plus de 32 pistes");
        let state = &mut self.tracks[position];
        if state.uid != Some(uid) {
            *state = TrackState::new();
            state.uid = Some(uid);
        }
        let Some(track) = cfg.tracks.iter().find(|t| t.uid == uid) else {
            // Legacy sessions can have multiple unassigned tracks (uid zero).
            if state.seen {
                add(&mut state.stem, audio);
            } else {
                state.stem[..len].copy_from_slice(audio);
            }
            state.seen = true;
            state.channel = Channel::default();
            add(&mut self.direct, audio);
            return;
        };
        state.seen = true;
        state.channel.run(&track.strip, audio);
        let (group, bus) = cfg.route(track);
        if let Some(i) = group {
            add(&mut self.groups[i].sum, audio);
        } else if let Some(i) = bus {
            add(&mut self.buses[i].sum, audio);
        } else {
            add(&mut self.direct, audio);
        }
        // Post-fader sends and isolated stems both respect downstream mutes.
        let group_gain = group.map_or([1.; 2], |i| cfg.groups[i].strip.gains());
        let bus_gain = bus.map_or([1.; 2], |i| cfg.buses[i].gains());
        for (i, &sample) in audio.iter().enumerate() {
            state.stem[i] = sample * group_gain[i % 2] * bus_gain[i % 2];
        }
        state.send(track, positions, &mut self.sends, len);
    }

    /// Write the unclipped sum, with both shared effects rendered exactly once.
    pub fn finish(&mut self, cfg: &MixSettings, out: &mut [f32]) {
        let len = out.len();
        assert!(len <= SAMPLES && len % 2 == 0);
        self.len = len;
        for t in &mut self.tracks {
            if !t.seen && t.uid.is_some() {
                *t = TrackState::new();
            }
        }
        out.copy_from_slice(&self.direct[..len]);
        for (group, g) in self.groups.iter_mut().zip(&cfg.groups) {
            let audio = &mut group.sum[..len];
            group.channel.run(&g.strip, audio);
            if (1..=4).contains(&g.bus) {
                add(&mut self.buses[g.bus as usize - 1].sum, audio);
            } else {
                add(out, audio);
            }
        }
        for (bus, strip) in self.buses.iter_mut().zip(&cfg.buses) {
            let audio = &mut bus.sum[..len];
            bus.channel.run(strip, audio);
            add(out, audio);
        }
        self.reverb.run(cfg, &mut self.sends[0][..len]);
        self.delay.run(cfg, &mut self.sends[1][..len]);
        for wet in &self.sends {
            add(out, wet);
        }
    }

    /// Isolated post-track signal with downstream gain, balance and mute.
    /// Group/bus EQ and compression operate on sums and are excluded here.
    /// With those processors off, all stems + both returns reconstruct the
    /// pre-master sum, up to float rounding. Read after finish(), before begin().
    pub fn stem(&self, uid: u32) -> &[f32] {
        self.tracks
            .iter()
            .find(|t| t.seen && t.uid == Some(uid))
            .map_or(&SILENCE[..self.len], |t| &t.stem[..self.len])
    }

    /// Separate wet stereo return, 0 for reverb and 1 for delay.
    pub fn returns(&self, index: usize) -> &[f32] {
        &self.sends.get(index).unwrap_or(&SILENCE)[..self.len]
    }
}
