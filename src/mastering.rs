//! Stereo mastering and programme metering for a 48 kHz interleaved stream.
//!
//! The processing path is causal. The limiter controls sample peaks. The
//! independent true-peak meter also measures overshoots between samples.
//! Reference: ITU-R BS.1770-5, Annexes 1 and 2, and EBU Tech 3341.
//! https://www.itu.int/rec/R-REC-BS.1770-5-202311-I/en
//! https://tech.ebu.ch/docs/tech/tech3341.pdf

use std::f64::consts::{PI, SQRT_2};

const RATE: usize = 48_000;
const HOP: usize = RATE / 10;
const WINDOW: usize = HOP * 4;
const FLOOR: f32 = -120.0;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct MasterSettings {
    pub enabled: bool,
    pub trim: f32,
    pub eq: bool,
    pub low: f32,
    pub mid: f32,
    pub high: f32,
    pub multi: bool,
    pub thresholds: [f32; 3],
    pub ratio: f32,
    pub limiter: bool,
    pub ceiling: f32,
}

impl Default for MasterSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            trim: 0.0,
            eq: false,
            low: 0.0,
            mid: 0.0,
            high: 0.0,
            multi: false,
            thresholds: [-20.0; 3],
            ratio: 3.0,
            limiter: false,
            ceiling: -1.0,
        }
    }
}

impl MasterSettings {
    fn valid(&self) -> bool {
        [self.trim, self.low, self.mid, self.high]
            .iter()
            .all(|v| (-12.0..=12.0).contains(v))
            && self.thresholds.iter().all(|v| (-60.0..=0.0).contains(v))
            && (1.0..=20.0).contains(&self.ratio)
            && (-12.0..=0.0).contains(&self.ceiling)
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.valid() {
            Ok(())
        } else {
            Err("Réglage de mastering hors limites.".into())
        }
    }
}

fn linear(db: f32) -> f64 {
    10.0_f64.powf(f64::from(db) / 20.0)
}

#[derive(Clone, Copy)]
struct Coeff {
    b: [f64; 3],
    a: [f64; 2],
}
impl Coeff {
    const FLAT: Self = Self {
        b: [1., 0., 0.],
        a: [0.; 2],
    };
    fn normalized(b: [f64; 3], a: [f64; 3]) -> Self {
        Self {
            b: b.map(|v| v / a[0]),
            a: [a[1] / a[0], a[2] / a[0]],
        }
    }
    // Constant-Q mid and monotone low/high shelves. Each section is unity
    // when flat, so disabling or zeroing it cannot colour the other bands.
    fn bell(db: f32) -> Self {
        if db == 0.0 {
            return Self::FLAT;
        }
        let a = linear(db).sqrt();
        let (s, c) = (2.0 * PI * 1200.0 / RATE as f64).sin_cos();
        let alpha = s / (2.0 * 0.85);
        Self::normalized(
            [1. + alpha * a, -2. * c, 1. - alpha * a],
            [1. + alpha / a, -2. * c, 1. - alpha / a],
        )
    }
    fn shelf(db: f32, high: bool) -> Self {
        if db == 0.0 {
            return Self::FLAT;
        }
        let a = linear(db).sqrt();
        let (s, c) = (2. * PI * if high { 6000. } else { 150. } / RATE as f64).sin_cos();
        let r = SQRT_2 * a.sqrt() * s;
        let (p, m) = (a + 1., a - 1.);
        if high {
            Self::normalized(
                [
                    a * (p + m * c + r),
                    -2. * a * (m + p * c),
                    a * (p + m * c - r),
                ],
                [p - m * c + r, 2. * (m - p * c), p - m * c - r],
            )
        } else {
            Self::normalized(
                [
                    a * (p - m * c + r),
                    2. * a * (m - p * c),
                    a * (p - m * c - r),
                ],
                [p + m * c + r, -2. * (m + p * c), p + m * c - r],
            )
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Filter {
    z1: f64,
    z2: f64,
}
impl Filter {
    #[inline]
    fn run(&mut self, c: Coeff, x: f64) -> f64 {
        let y = c.b[0] * x + self.z1;
        self.z1 = c.b[1] * x + self.z2 - c.a[0] * y;
        self.z2 = c.b[2] * x - c.a[1] * y;
        y
    }
    fn clear_denormals(&mut self) {
        if self.z1.abs() < 1e-30 && self.z2.abs() < 1e-30 {
            *self = Self::default();
        }
    }
}

fn decay(seconds: f64) -> f64 {
    (-1.0 / (seconds * RATE as f64)).exp()
}

// A trapezoidal one-pole split. high = input - low, so recombining the
// three bands at unity restores the input without delay or phase rotation.
struct Crossover {
    pole: f64,
    state: [f64; 2],
}
impl Crossover {
    fn new(hz: f64) -> Self {
        let g = (PI * hz / RATE as f64).tan();
        Self {
            pole: g / (1. + g),
            state: [0.; 2],
        }
    }
    #[inline]
    fn low(&mut self, channel: usize, x: f64) -> f64 {
        let delta = (x - self.state[channel]) * self.pole;
        let low = self.state[channel] + delta;
        self.state[channel] = low + delta;
        low
    }
}

struct Compressor {
    cross: [Crossover; 2],
    envelope: [f64; 3],
    gain: [f64; 3],
    thresholds: [f64; 3],
    slope: f64,
    attack: f64,
    release: f64,
}
impl Compressor {
    fn new() -> Self {
        Self {
            cross: [Crossover::new(180.), Crossover::new(3000.)],
            envelope: [0.; 3],
            gain: [1.; 3],
            thresholds: [1.; 3],
            slope: 0.,
            attack: decay(0.005),
            release: decay(0.110),
        }
    }
    fn run(&mut self, x: &mut [f64; 2]) {
        let mut bands = [[0.; 2]; 3];
        for ch in 0..2 {
            let low = self.cross[0].low(ch, x[ch]);
            let mid = self.cross[1].low(ch, x[ch] - low);
            bands[0][ch] = low;
            bands[1][ch] = mid;
            bands[2][ch] = x[ch] - low - mid;
        }
        for (i, [l, r]) in bands.into_iter().enumerate() {
            // A linked stereo peak detector avoids moving the stereo image.
            let level = l.abs().max(r.abs()).max(self.envelope[i] * self.release);
            self.envelope[i] = level;
            let target = if level > self.thresholds[i] {
                (self.thresholds[i] / level).powf(self.slope)
            } else {
                1.0
            };
            self.gain[i] = target + self.attack * (self.gain[i] - target);
            let delta = self.gain[i] - 1.0;
            x[0] += l * delta;
            x[1] += r * delta;
        }
    }
}

struct Chain {
    settings: MasterSettings,
    eq: [Coeff; 3],
    filters: [[Filter; 3]; 2],
    comp: Compressor,
    trim: f64,
    ceiling: f64,
    gain: f64,
    release: f64,
}
impl Chain {
    fn new() -> Self {
        Self {
            settings: MasterSettings::default(),
            eq: [Coeff::FLAT; 3],
            filters: Default::default(),
            comp: Compressor::new(),
            trim: 1.,
            ceiling: 1.,
            gain: 1.,
            release: decay(0.080),
        }
    }
    fn prepare(&mut self, s: &MasterSettings) {
        if *s == self.settings {
            return;
        }
        if !s.enabled || !s.valid() {
            if self.settings.enabled {
                *self = Self::new();
            }
            return;
        }
        if !s.eq || !self.settings.eq {
            self.filters = Default::default();
        }
        self.eq = [
            Coeff::shelf(s.low, false),
            Coeff::bell(s.mid),
            Coeff::shelf(s.high, true),
        ];
        if !s.multi || !self.settings.multi || s.ratio == 1.0 {
            self.comp = Compressor::new();
        }
        self.comp.thresholds = s.thresholds.map(linear);
        self.comp.slope = 1.0 - 1.0 / f64::from(s.ratio);
        self.trim = linear(s.trim);
        self.ceiling = linear(s.ceiling);
        if !s.limiter {
            self.gain = 1.0;
        }
        self.settings = s.clone();
    }
    #[inline]
    fn run(&mut self, x: &mut [f64; 2]) {
        if self.settings.eq {
            for (sample, filters) in x.iter_mut().zip(&mut self.filters) {
                for (filter, c) in filters.iter_mut().zip(self.eq) {
                    *sample = filter.run(c, *sample);
                }
            }
        }
        if self.settings.multi && self.comp.slope > 0.0 {
            self.comp.run(x);
        }
        for sample in &mut *x {
            *sample *= self.trim;
        }
        if self.settings.limiter {
            let peak = x[0].abs().max(x[1].abs());
            let allowed = if peak > self.ceiling {
                self.ceiling / peak
            } else {
                1.0
            };
            self.gain = allowed.min(1.0 - (1.0 - self.gain) * self.release);
            for sample in x {
                *sample *= self.gain;
            }
        }
    }
    fn clear_denormals(&mut self) {
        for filter in self.filters.iter_mut().flatten() {
            filter.clear_denormals();
        }
        for cross in &mut self.comp.cross {
            for v in &mut cross.state {
                if v.abs() < 1e-30 {
                    *v = 0.0;
                }
            }
        }
        for env in &mut self.comp.envelope {
            if *env < 1e-30 {
                *env = 0.;
            }
        }
    }
}

// ITU-R BS.1770-5, Annex 1, Tables 1 and 2. These coefficients are specific
// to 48 kHz. Both stereo channels have unit power weight after filtering.
const K_SHELF: Coeff = Coeff {
    b: [1.53512485958697, -2.69169618940638, 1.19839281085285],
    a: [-1.69065929318241, 0.73248077421585],
};
const K_RLB: Coeff = Coeff {
    b: [1., -2., 1.],
    a: [-1.99004745483398, 0.99007225036621],
};

fn loudness(power: f64) -> f32 {
    if power <= 0.0 {
        return FLOOR;
    }
    ((-0.691 + 10.0 * power.log10()) as f32).max(FLOOR)
}

// Running, bounded two-stage gate. A 0.01 LU index groups similar blocks;
// counts and sums use their actual powers. Only a group straddling the
// relative threshold can be ambiguous. No growing history on long sessions.
#[derive(Default, Clone, Copy)]
struct Group {
    sum: f64,
    blocks: u64,
}
impl Group {
    fn add(&mut self, other: Self) {
        self.sum += other.sum;
        self.blocks += other.blocks;
    }
    fn mean(self) -> f64 {
        self.sum / self.blocks.max(1) as f64
    }
}
struct Integrated {
    absolute: Group,
    bins: Vec<Group>,
    value: f32,
}
impl Integrated {
    fn new() -> Self {
        Self {
            absolute: Group::default(),
            bins: vec![Group::default(); 11001],
            value: FLOOR,
        }
    }
    fn reset(&mut self) {
        self.absolute = Group::default();
        self.bins.fill(Group::default());
        self.value = FLOOR;
    }
    fn block(&mut self, energy: f64) {
        if energy <= 0. {
            return;
        }
        let lu = -0.691 + 10. * energy.log10();
        if lu <= -70.0 {
            return;
        }
        let i = (((lu + 70.) * 100.) as usize).min(self.bins.len() - 1);
        let block = Group {
            sum: energy,
            blocks: 1,
        };
        self.absolute.add(block);
        self.bins[i].add(block);
        // Subtracting 10 LU is division of mean-square energy by ten.
        let threshold = self.absolute.mean() * 0.1;
        let mut gated = Group::default();
        for &group in &self.bins {
            if group.sum > threshold * group.blocks as f64 {
                gated.add(group);
            }
        }
        self.value = loudness(gated.mean());
    }
}

// Annex 2, four polyphase FIR phases. Integer taps are exact multiples
// of 1/8192. Floating-point headroom makes the fixed-point shifts unnecessary.
const FIR: [[f64; 4]; 12] = [
    [14., -239., -155., -68.],
    [90., 240., 271., 122.],
    [-161., -424., -477., -218.],
    [272., 730., 832., 390.],
    [-487., -1364., -1641., -838.],
    [1125., 3810., 6388., 7964.],
    [7964., 6388., 3810., 1125.],
    [-838., -1641., -1364., -487.],
    [390., 832., 730., 272.],
    [-218., -477., -424., -161.],
    [122., 271., 240., 90.],
    [-68., -155., -239., 14.],
];
#[derive(Clone, Copy, Default)]
struct TruePeak {
    history: [[f64; 12]; 2],
    max: f64,
}
impl TruePeak {
    #[inline]
    fn push(&mut self, x: [f64; 2]) {
        for (history, sample) in self.history.iter_mut().zip(x) {
            history.copy_within(..11, 1);
            history[0] = sample;
            let mut phase = [0.0; 4];
            for (tap, &v) in FIR.iter().zip(history.iter()) {
                phase[0] += v * tap[0];
                phase[1] += v * tap[1];
                phase[2] += v * tap[2];
                phase[3] += v * tap[3];
            }
            // Never report a lower peak than one present in the PCM itself.
            self.max = self.max.max(sample.abs());
            for v in phase {
                self.max = self.max.max(v.abs() / 8192.0);
            }
        }
    }
    fn db(&self) -> f32 {
        if self.max <= 0.0 {
            FLOOR
        } else {
            ((20.0 * self.max.log10()) as f32).max(FLOOR)
        }
    }
}

struct Meter {
    k: [[Filter; 2]; 2],
    window: Vec<f64>,
    cursor: usize,
    full: bool,
    sum: f64,
    hops: [f64; 4],
    integrated: Integrated,
    peak: TruePeak,
}
impl Meter {
    fn new() -> Self {
        Self {
            k: Default::default(),
            window: vec![0.; WINDOW],
            cursor: 0,
            full: false,
            sum: 0.,
            hops: [0.; 4],
            integrated: Integrated::new(),
            peak: TruePeak::default(),
        }
    }
    fn reset(&mut self) {
        self.k = Default::default();
        self.window.fill(0.);
        self.cursor = 0;
        self.full = false;
        self.sum = 0.;
        self.hops = [0.; 4];
        self.integrated.reset();
        self.peak = TruePeak::default();
    }
    #[inline]
    fn push(&mut self, x: [f64; 2]) {
        self.peak.push(x);
        let mut energy = 0.;
        for ([shelf, rlb], sample) in self.k.iter_mut().zip(x) {
            let weighted = rlb.run(K_RLB, shelf.run(K_SHELF, sample));
            energy += weighted * weighted;
        }
        let hop = self.cursor / HOP;
        self.sum += energy - self.window[self.cursor];
        self.window[self.cursor] = energy;
        self.hops[hop] += energy;
        self.cursor += 1;
        if self.cursor % HOP == 0 {
            // Periodic re-sum removes numerical drift after loud passages.
            self.sum = self.hops.iter().sum();
            if self.cursor == WINDOW {
                self.full = true;
                self.cursor = 0;
            }
            if self.full {
                self.integrated.block(self.sum / WINDOW as f64);
            }
            self.hops[self.cursor / HOP] = 0.;
            for filter in self.k.iter_mut().flatten() {
                filter.clear_denormals();
            }
        }
    }
}

pub struct Mastering {
    chain: Chain,
    meter: Meter,
}
impl Mastering {
    pub fn new() -> Self {
        Self {
            chain: Chain::new(),
            meter: Meter::new(),
        }
    }
    /// Restart the measurement without interrupting an audible compressor or EQ.
    pub fn reset_meter(&mut self) {
        self.meter.reset();
    }

    /// Reset programme statistics and filter histories, keeping the buffers.
    pub fn reset(&mut self) {
        self.chain = Chain::new();
        self.meter.reset();
    }

    /// Interleaved stereo frames. Meter the actual f32 output in both modes.
    pub fn process(&mut self, settings: &MasterSettings, samples: &mut [f32]) {
        self.chain.prepare(settings);
        for pair in samples.chunks_exact_mut(2) {
            let mut x = [pair[0] as f64, pair[1] as f64];
            for v in &mut x {
                if !v.is_finite() {
                    *v = 0.;
                }
            }
            if self.chain.settings.enabled {
                self.chain.run(&mut x);
            }
            for i in 0..2 {
                pair[i] = x[i].clamp(f32::MIN as f64, f32::MAX as f64) as f32;
            }
            self.meter.push([pair[0] as f64, pair[1] as f64]);
        }
        self.chain.clear_denormals();
    }
    /// Momentary LUFS (400 ms sliding), gated integrated LUFS and maximum
    /// dBTP since reset. The first complete integrated block ends at 400 ms.
    pub fn readings(&self) -> [f32; 3] {
        [
            loudness(self.meter.sum / WINDOW as f64),
            self.meter.integrated.value,
            self.meter.peak.db(),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(value: f32, reference: f32, tolerance: f32) {
        assert!(
            (value - reference).abs() <= tolerance,
            "{value} vs {reference} ± {tolerance}"
        );
    }

    fn tone(hz: f64, amplitude: f64, frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let sample = (amplitude * (2. * PI * hz * i as f64 / RATE as f64).sin()) as f32;
                [sample, sample]
            })
            .collect()
    }

    #[test]
    fn ebu_3341_stereo_reference_and_silence() {
        // EBU Tech 3341, test 1: an in-phase 1 kHz stereo sine, 20 s.
        let mut m = Mastering::new();
        let s = MasterSettings::default();
        assert_eq!(m.readings(), [FLOOR; 3]);
        let mut audio = tone(1000., linear(-23.), HOP);
        let original = audio.clone();
        for i in 1..=200 {
            m.process(&s, &mut audio);
            if i < 4 {
                assert_eq!(m.readings()[1], FLOOR);
            }
        }
        assert_eq!(audio, original);
        let [momentary, integrated, peak] = m.readings();
        near(momentary, -23., 0.1);
        near(integrated, -23., 0.1);
        near(peak, -23., 0.2);
        assert_eq!(m.meter.integrated.absolute.blocks, 197);
        audio.fill(0.);
        for _ in 0..10 {
            m.process(&s, &mut audio);
        }
        assert_eq!(m.readings()[0], FLOOR);
        near(m.readings()[1], -23., 0.1);
        assert_eq!(m.readings()[2], peak);
        m.reset();
        assert_eq!(m.readings(), [FLOOR; 3]);
        let mut mono = tone(1000., linear(-23.), WINDOW);
        for r in mono.iter_mut().skip(1).step_by(2) {
            *r = 0.;
        }
        m.process(&s, &mut mono);
        near(m.readings()[1], -26.0103, 0.1);
    }

    #[test]
    fn absolute_and_relative_gate_reconsider_prior_blocks() {
        let mut integrated = Integrated::new();
        let power = |level: f64| 10.0_f64.powf((level + 0.691) / 10.0);
        integrated.block(power(-72.));
        assert_eq!(integrated.absolute.blocks, 0);
        assert_eq!(integrated.value, FLOOR);
        integrated.block(power(-36.));
        near(integrated.value, -36., 0.001);
        integrated.block(power(-23.));
        near(integrated.value, -23., 0.001);
        for _ in 0..10 {
            integrated.block(power(-36.));
        }
        near(
            integrated.value,
            loudness((11. * power(-36.) + power(-23.)) / 12.),
            0.001,
        );
    }

    #[test]
    fn ebu_3341_true_peak_cases_15_to_19() {
        // 10 ms fades. At fs/4 with phase 45° the PCM misses the peak by
        // about 3 dB. The last case exceeds full scale between samples.
        let s = MasterSettings::default();
        let mut m = Mastering::new();
        for (divisor, phase, amplitude, expected) in [
            (4., 0., 0.5, -6.),
            (4., 45., 0.5, -6.),
            (6., 60., 0.5, -6.),
            (8., 67.5, 0.5, -6.),
            (4., 45., 1.41, 3.),
        ] {
            m.reset();
            let mut audio = Vec::new();
            for i in 0..HOP {
                let fade = (i.min(HOP - 1 - i) as f64 / 480.).min(1.);
                let x =
                    (fade * amplitude * (2. * PI * i as f64 / divisor + phase * PI / 180.).sin())
                        as f32;
                audio.extend_from_slice(&[0., x]);
            }
            if phase == 45. {
                assert!(audio.iter().all(|v| v.abs() < 1.));
            }
            for part in audio.chunks_mut(254) {
                m.process(&s, part);
            }
            let peak = m.readings()[2];
            assert!(
                (expected - 0.4..=expected + 0.2).contains(&peak),
                "{divisor} {phase} -> {peak}"
            );
        }
    }

    #[test]
    fn bypass_gain_limiter_and_linked_stereo() {
        let mut m = Mastering::new();
        let mut s = MasterSettings {
            trim: 6.0,
            limiter: true,
            ceiling: -3.0,
            ..Default::default()
        };
        let input = [0.8, -0.4, 0.2, -0.1];
        let mut audio = input;
        m.process(&s, &mut audio);
        assert_eq!(audio, input);
        s.enabled = true;
        m.process(&s, &mut audio);
        near(audio[0], linear(-3.) as f32, 1e-6);
        near(audio[1], -audio[0] * 0.5, 1e-6);
        assert!(audio[2] < 0.2);
        s.limiter = false;
        let mut audio = [0.1, 0.0];
        m.process(&s, &mut audio);
        near(audio[0], 0.1 * linear(6.) as f32, 1e-6);
        s.enabled = false;
        let mut audio = [f32::NAN, f32::INFINITY, 0.3, -0.3];
        m.process(&s, &mut audio);
        assert_eq!(audio, [0., 0., 0.3, -0.3]);
        assert!(m.readings().iter().all(|v| v.is_finite()));
    }

    fn relative_level(s: &MasterSettings, hz: f64) -> f32 {
        let mut audio = tone(hz, 0.5, WINDOW);
        let power = |a: &[f32]| {
            a[WINDOW..]
                .iter()
                .map(|&v| f64::from(v).powi(2))
                .sum::<f64>()
        };
        let before = power(&audio);
        Mastering::new().process(s, &mut audio);
        (10. * (power(&audio) / before).log10()) as f32
    }

    #[test]
    fn eq_and_three_independent_compressor_detectors() {
        let mut s = MasterSettings {
            enabled: true,
            eq: true,
            low: 6.,
            ..Default::default()
        };
        near(relative_level(&s, 30.), 6., 0.1);
        s.low = 0.;
        s.mid = -6.;
        near(relative_level(&s, 1200.), -6., 0.1);
        s.mid = 0.;
        s.high = 6.;
        near(relative_level(&s, 18000.), 6., 0.1);
        s.eq = false;
        s.multi = true;
        s.ratio = 8.;
        for (index, hz) in [30., 900., 15000.].into_iter().enumerate() {
            s.thresholds = [0.; 3];
            near(relative_level(&s, hz), 0., 0.001);
            s.thresholds[index] = -30.;
            assert!(relative_level(&s, hz) < -6.);
        }
    }

    #[test]
    fn result_is_independent_of_callback_size_and_reset_clears_state() {
        let s = MasterSettings {
            enabled: true,
            eq: true,
            multi: true,
            limiter: true,
            low: 3.,
            mid: -2.,
            high: 1.,
            trim: 9.,
            ..Default::default()
        };
        let input = tone(1000., 0.8, WINDOW + 2311);
        let mut a = input.clone();
        let mut m = Mastering::new();
        m.process(&s, &mut a);
        let reference = m.readings();
        m.reset();
        let mut b = input.clone();
        for part in b.chunks_mut(2 * 127) {
            m.process(&s, part);
            assert_eq!(m.readings(), m.readings());
        }
        assert_eq!(a, b);
        assert_eq!(reference, m.readings());
        m.reset();
        let mut silent = [0.; 512];
        m.process(&s, &mut silent);
        assert_eq!(silent, [0.; 512]);
        assert_eq!(m.readings(), [FLOOR; 3]);
    }

    #[test]
    fn settings_bounds_are_inclusive_and_reject_non_finite() {
        let s = MasterSettings {
            trim: 12.,
            low: -12.,
            mid: 12.,
            high: -12.,
            thresholds: [-60., 0., -23.],
            ratio: 20.,
            ceiling: -12.,
            ..Default::default()
        };
        s.validate().unwrap();
        for bad in [
            MasterSettings {
                low: 12.1,
                ..s.clone()
            },
            MasterSettings {
                ratio: 0.99,
                ..s.clone()
            },
            MasterSettings {
                ceiling: 0.01,
                ..s.clone()
            },
            MasterSettings {
                thresholds: [-61.; 3],
                ..s.clone()
            },
            MasterSettings {
                high: f32::NAN,
                ..s.clone()
            },
            MasterSettings {
                trim: f32::INFINITY,
                ..s
            },
        ] {
            assert!(bad.validate().is_err());
        }
    }
}
