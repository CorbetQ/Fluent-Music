//! Stereo playback, recording monitor for MIDI notes and offline rendering.
//! The transport works in sixteenths. All DSP state belongs to this engine,
//! so changing the size of the output buffers does not change note timing.

use crate::model::{Project, Track};
use rustysynth::{SoundFont, Synthesizer, SynthesizerSettings};
use std::f32::consts::TAU;
use std::sync::Arc;

const VOICES: usize = 128;
const MAX_TRACKS: usize = 32;
const BPM_PRECISION: u64 = 1_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Instrument {
    Kick,
    Snare,
    Hat,
    Bass,
    Keys,
    Pad,
    Lead,
    Sf2,
}

impl Instrument {
    fn from_track(track: &Track) -> Option<Self> {
        Some(match track.instrument.as_str() {
            "kick" => Self::Kick,
            "snare" => Self::Snare,
            "hat" => Self::Hat,
            "bass" => Self::Bass,
            "keys" | "audio" => Self::Keys,
            "pad" => Self::Pad,
            "lead" => Self::Lead,
            "sf2" => Self::Sf2,
            _ => return None,
        })
    }

    fn one_shot(self) -> bool {
        matches!(self, Self::Kick | Self::Snare | Self::Hat)
    }
}

fn finite(x: f32, fallback: f32) -> f32 {
    if x.is_finite() {
        x
    } else {
        fallback
    }
}

fn gains(track: &Track) -> [f32; 2] {
    let volume = finite(track.volume, 0.0).clamp(0.0, 1.5);
    let right = (finite(track.pan, 0.0).clamp(-1.0, 1.0) + 1.0) * 0.5;
    if track.instrument == "audio" {
        // Stereo balance preserves both channels at unity in the centre.
        [
            volume * ((1. - right) * 2.).min(1.).sqrt(),
            volume * (right * 2.).min(1.).sqrt(),
        ]
    } else {
        [volume * (1.0 - right).sqrt(), volume * right.sqrt()]
    }
}

// Keep the mix linear below the knee. The curve has a continuous first
// derivative and asymptotically approaches full scale above it.
pub(crate) fn limit(sample: f32) -> f32 {
    let x = finite(sample, 0.0);
    let excess = x.abs() - 0.8;
    if excess <= 0.0 {
        x
    } else {
        (1.0 - 0.2 / (1.0 + 5.0 * excess)).copysign(x)
    }
}

// Each sampler shares the sample data but has its own voices and gain/pan.
// Channel 0 is for sequenced notes, 1 for live input. Holding a key while
// the same note plays in the arrangement must not steal its note-off.
struct Sampler {
    synth: Synthesizer,
    remaining: [u32; 128],
    active: bool,
    bank: i32,
    program: i32,
}

impl Sampler {
    fn reset(&mut self) {
        self.active = false;
        self.remaining.fill(0);
        self.synth.reset();
        for channel in [0, 1] {
            self.synth.process_midi_message(channel, 0xB0, 0, self.bank);
            self.synth
                .process_midi_message(channel, 0xC0, self.program, 0);
        }
    }

    fn trigger(&mut self, gate: NoteGate, velocity: u8) {
        let channel = i32::from(gate.remaining.is_none());
        let pitch = i32::from(gate.pitch);
        if let Some(duration) = gate.remaining {
            self.remaining[gate.pitch as usize] = duration;
        }
        self.synth.note_off(channel, pitch);
        self.synth.note_on(channel, pitch, velocity.into());
        self.active = true;
    }

    fn end_step(&mut self, stop: bool) {
        if self.active {
            for (pitch, left) in self.remaining.iter_mut().enumerate() {
                if *left > 0 {
                    *left -= 1;
                    if *left == 0 || stop {
                        *left = 0;
                        self.synth.note_off(0, pitch as i32);
                    }
                }
            }
        }
    }

    fn mix(&mut self, buffer: &mut [f32], gain: [f32; 2]) {
        let mut left = [0.0; 256];
        let mut right = [0.0; 256];
        for stereo in buffer.chunks_mut(512) {
            let n = stereo.len() / 2;
            self.synth.render(&mut left[..n], &mut right[..n]);
            for (i, pair) in stereo.chunks_exact_mut(2).enumerate() {
                pair[0] += left[i] * gain[0];
                pair[1] += right[i] * gain[1];
            }
        }
    }
}

/// Prepare the bank and allocate all sample players before entering the audio thread.
pub struct PreparedSoundFont {
    rate: u32,
    samplers: Vec<Sampler>,
}

impl PreparedSoundFont {
    pub fn new(font: &Arc<SoundFont>, rate: u32, bank: u16, program: u8) -> Result<Self, String> {
        if !font.get_presets().iter().any(|preset| {
            preset.get_bank_number() == i32::from(bank)
                && preset.get_patch_number() == i32::from(program)
        }) {
            return Err("Le préréglage demandé est absent de la banque SF2.".into());
        }
        let mut settings = SynthesizerSettings::new(rate as i32);
        settings.block_size = 16;
        settings.maximum_polyphony = 64;
        settings.enable_reverb_and_chorus = false;
        let mut samplers = Vec::with_capacity(MAX_TRACKS);
        for _ in 0..MAX_TRACKS {
            let mut sampler = Sampler {
                synth: Synthesizer::new(font, &settings).map_err(|error| error.to_string())?,
                remaining: [0; 128],
                active: false,
                bank: bank.into(),
                program: program.into(),
            };
            sampler.reset();
            samplers.push(sampler);
        }
        Ok(Self { rate, samplers })
    }
}

struct Envelope {
    level: f32,
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
    releasing: bool,
}

impl Envelope {
    // Time constants are specified in seconds to -60 dB from the target.
    fn new(rate: f32, a: f32, d: f32, s: f32, r: f32) -> Self {
        Self {
            level: 0.0,
            attack: 1.0 / (rate * a).max(1.0),
            decay: (-6.907755 / (rate * d)).exp(),
            sustain: s,
            release: (-6.907755 / (rate * r)).exp(),
            releasing: false,
        }
    }

    fn next(&mut self) -> f32 {
        if self.releasing {
            self.level *= self.release;
        } else if self.attack > 0.0 {
            self.level += self.attack;
            if self.level >= 1.0 {
                self.level = 1.0;
                self.attack = 0.0;
            }
        } else {
            self.level = self.sustain + (self.level - self.sustain) * self.decay;
        }
        self.level
    }

    fn done(&self) -> bool {
        (self.releasing || (self.sustain == 0.0 && self.attack == 0.0)) && self.level < 0.00003
    }
}

#[derive(Clone, Copy)]
struct NoteGate {
    pitch: u8,
    // None means held on the keyboard. Scheduled lengths follow tempo
    // changes and remain valid across the end of the loop.
    remaining: Option<u32>,
}

impl NoteGate {
    fn end_step(&mut self) -> bool {
        if let Some(n) = self.remaining.as_mut() {
            *n = n.saturating_sub(1);
            return *n == 0;
        }
        false
    }
}

struct Voice {
    track: usize,
    kind: Instrument,
    gate: NoteGate,
    envelope: Envelope,
    gain: f32,
    phase: [f32; 3],
    increment: f32,
    transient: f32,
    transient_decay: f32,
    filter: f32,
    state: [f32; 2],
    noise: u32,
    inv_rate: f32,
}

// Oscillator phase is measured in cycles. Return the phase before advancing.
#[inline]
fn advance(phase: &mut f32, increment: f32) -> f32 {
    let value = *phase;
    *phase += increment;
    if *phase >= 1.0 {
        *phase -= 1.0;
    }
    value
}

#[inline]
fn sine(phase: f32) -> f32 {
    (phase * TAU).sin()
}

// A two-sample polyBLEP correction softens spectral aliases at each wrap.
#[inline]
fn saw(p: f32, delta: f32) -> f32 {
    let raw = 2.0 * p - 1.0;
    if p < delta {
        raw + (1.0 - p / delta).powi(2)
    } else if p > 1.0 - delta {
        raw - (1.0 + (p - 1.0) / delta).powi(2)
    } else {
        raw
    }
}

impl Voice {
    fn new(
        track: usize,
        kind: Instrument,
        gate: NoteGate,
        velocity: u8,
        rate: u32,
        seed: u32,
    ) -> Self {
        let rate = rate as f32;
        let note_hz = 440.0 * 2.0_f32.powf((gate.pitch as f32 - 69.0) / 12.0);
        let tuning = 2.0_f32.powf(((gate.pitch as f32 - 42.0) / 72.0).clamp(-0.5, 0.5));
        // Frequency, gain, attack, decay, sustain, release, brightness decay,
        // low-pass cutoff. Percussive sounds run their full decay independently.
        let (hz, level, a, d, s, r, bright, cutoff) = match kind {
            Instrument::Kick => (48.0 * tuning, 1.08, 0.0006, 0.68, 0.0, 0.1, 0.018, 0.0),
            Instrument::Snare => (184.0 * tuning, 0.92, 0.0004, 0.39, 0.0, 0.1, 0.049, 2400.0),
            Instrument::Hat => (6050.0 * tuning, 0.46, 0.0003, 0.15, 0.0, 0.1, 0.021, 6800.0),
            Instrument::Bass => (note_hz, 0.78, 0.006, 0.45, 0.71, 0.12, 0.065, 650.0),
            Instrument::Keys => (note_hz, 0.54, 0.004, 1.8, 0.24, 0.38, 0.175, 0.0),
            Instrument::Pad => (note_hz, 0.48, 0.15, 1.6, 0.76, 0.94, 0.42, 1550.0),
            Instrument::Lead => (note_hz, 0.59, 0.012, 0.5, 0.69, 0.19, 0.16, 3100.0),
            Instrument::Sf2 => unreachable!("SoundFont voices belong to the sampler"),
        };
        let dynamic = velocity.min(127) as f32 / 127.0;
        Self {
            track,
            kind,
            gate,
            envelope: Envelope::new(rate, a, d, s, r),
            gain: dynamic * dynamic.sqrt() * level,
            phase: [0.0, 0.0, 0.0],
            increment: (hz / rate).min(0.45),
            transient: 1.0,
            transient_decay: (-1.0_f32 / (bright * rate)).exp(),
            filter: 1.0 - (-TAU * cutoff / rate).exp(),
            state: [0.0; 2],
            noise: seed.max(1),
            inv_rate: 1.0 / rate,
        }
    }

    fn high_noise(&mut self) -> f32 {
        self.noise ^= self.noise << 13;
        self.noise ^= self.noise >> 17;
        self.noise ^= self.noise << 5;
        let white = (self.noise as i32) as f32 / 2147483648.0;
        let high = white - self.state[0];
        self.state[0] += self.filter * high;
        high
    }

    fn next(&mut self) -> [f32; 2] {
        let bend = self.transient;
        self.transient = if bend > 1e-10 {
            bend * self.transient_decay
        } else {
            0.0
        };
        let dt = self.increment;
        let (mid, side) = match self.kind {
            Instrument::Kick => {
                let p = advance(&mut self.phase[0], (dt * (1.0 + 3.2 * bend)).min(0.48));
                let body = sine(p);
                (
                    body * (1.18 - 0.18 * body * body) + 0.09 * bend * sine(3.0 * p),
                    0.0,
                )
            }
            Instrument::Snare => {
                let p = advance(&mut self.phase[0], dt * (1.0 + 0.2 * bend));
                let wire = self.high_noise();
                (
                    0.50 * wire + bend * (0.46 * sine(p) + 0.16 * sine(2.0 * p)),
                    0.0,
                )
            }
            Instrument::Hat => {
                let metal = sine(advance(&mut self.phase[0], dt))
                    * sine(advance(&mut self.phase[1], 0.53 * dt));
                (0.65 * self.high_noise() + 0.33 * metal, 0.0)
            }
            Instrument::Bass => {
                let p = advance(&mut self.phase[0], dt);
                let color = saw(p, dt) * (0.23 + 0.42 * bend);
                self.state[0] += self.filter * (color - self.state[0]);
                (0.86 * sine(p) - self.state[0], 0.0)
            }
            Instrument::Keys => {
                let p = advance(&mut self.phase[0], dt);
                let q = advance(&mut self.phase[1], dt * 1.002);
                let modulation = 0.17 * bend * (1.0 - 4.0 * dt).max(0.0) * sine(p * 2.0);
                let tine = sine(p + modulation);
                let detuned = sine(q + modulation);
                (0.76 * tine + 0.24 * detuned, 0.12 * (detuned - tine))
            }
            Instrument::Pad => {
                let left = saw(advance(&mut self.phase[0], dt * 0.994), dt * 0.994);
                let right = saw(advance(&mut self.phase[1], dt * 1.006), dt * 1.006);
                let center = sine(advance(&mut self.phase[2], dt));
                self.state[0] += self.filter * (left - self.state[0]);
                self.state[1] += self.filter * (right - self.state[1]);
                (
                    0.45 * center - 0.31 * (self.state[0] + self.state[1]),
                    0.24 * (self.state[0] - self.state[1]),
                )
            }
            Instrument::Lead => {
                let vibrato = sine(advance(&mut self.phase[1], 5.3 * self.inv_rate));
                let delta = dt * (1.0 + 0.004 * vibrato * (1.0 - bend));
                let p = advance(&mut self.phase[0], delta);
                let bright = 0.78 * saw(p, delta) - 0.43 * sine(p);
                self.state[0] += self.filter * (bright - self.state[0]);
                (self.state[0], 0.0)
            }
            Instrument::Sf2 => unreachable!(),
        };
        let gain = self.gain * self.envelope.next();
        [(mid - side) * gain, (mid + side) * gain]
    }
}

pub struct Engine {
    pub mastering: crate::mastering::Mastering,
    pub router: Box<crate::graph::Router>,
    rate: u32,
    project: Option<Arc<Project>>,
    instruments: [Option<Instrument>; MAX_TRACKS],
    gain: [[f32; 2]; MAX_TRACKS],
    master: f32,
    voices: Vec<Voice>,
    soundfont: Option<PreparedSoundFont>,
    playing: bool,
    looping: bool,
    position: u32,
    total_steps: u32,
    // Each frame adds BPM in millionths. A sixteenth lasts 15 / BPM
    // seconds, so the modulus is independent of the current tempo.
    phase: u64,
    tempo: u64,
    ticks_per_step: u64,
    pending_step: bool,
    seed: u32,
}

impl Engine {
    pub fn new(rate: u32) -> Self {
        let rate = rate.max(1);
        Self {
            rate,
            router: crate::graph::Router::native(),
            mastering: crate::mastering::Mastering::new(),
            project: None,
            instruments: [None; MAX_TRACKS],
            gain: [[0.0; 2]; MAX_TRACKS],
            master: 1.0,
            voices: Vec::with_capacity(VOICES),
            soundfont: None,
            playing: false,
            looping: true,
            position: 0,
            total_steps: 16,
            phase: 0,
            tempo: 120 * BPM_PRECISION,
            ticks_per_step: u64::from(rate) * 15 * BPM_PRECISION,
            pending_step: true,
            seed: 1,
        }
    }

    pub fn set_project(&mut self, project: Arc<Project>) {
        if self
            .project
            .as_ref()
            .is_some_and(|p| Arc::ptr_eq(p, &project))
        {
            return;
        }
        if self.project.as_ref().is_some_and(|old| {
            !old.tracks
                .iter()
                .map(|t| t.uid)
                .eq(project.tracks.iter().map(|t| t.uid))
        }) {
            self.silence();
        }
        let bpm = finite(project.bpm, 120.0).clamp(1.0, 1000.0);
        self.tempo = ((bpm as f64 * BPM_PRECISION as f64).round() as u64).min(self.ticks_per_step);
        self.total_steps = project.bars.max(1).saturating_mul(16);
        if self.position >= self.total_steps {
            self.seek(0);
        }
        self.master = finite(project.master, 0.0).clamp(0.0, 1.5);
        let solo = project.tracks.iter().any(|t| t.solo);
        self.instruments.fill(None);
        for (i, t) in project.tracks.iter().take(MAX_TRACKS).enumerate() {
            if !t.mute && (!solo || t.solo) {
                self.instruments[i] = Instrument::from_track(t);
                self.gain[i] = gains(t);
            }
        }
        self.voices
            .retain(|v| self.instruments[v.track] == Some(v.kind));
        if let Some(font) = self.soundfont.as_mut() {
            for (i, sampler) in font.samplers.iter_mut().enumerate() {
                if sampler.active && self.instruments[i] != Some(Instrument::Sf2) {
                    sampler.reset();
                }
            }
        }
        self.project = Some(project);
    }

    /// Return the retired bank for disposal away from the render thread.
    /// If prepared for another rate, return the rejected bank unchanged.
    pub fn set_soundfont(&mut self, font: Option<PreparedSoundFont>) -> Option<PreparedSoundFont> {
        if font.as_ref().is_some_and(|f| f.rate != self.rate) {
            return font;
        }
        std::mem::replace(&mut self.soundfont, font)
    }

    fn silence(&mut self) {
        self.router.reset();
        self.voices.clear();
        if let Some(font) = self.soundfont.as_mut() {
            for sampler in &mut font.samplers {
                if sampler.active {
                    sampler.reset();
                }
            }
        }
    }

    pub fn seek(&mut self, step: u32) {
        self.silence();
        self.mastering.reset();
        self.position = step % self.total_steps;
        self.phase = 0;
        self.pending_step = true;
        self.seed = 1;
    }

    pub fn step(&self) -> f64 {
        self.position as f64 + self.phase as f64 / self.ticks_per_step as f64
    }

    /// Number of complete stereo frames through the last measure, before tails.
    pub fn arrangement_frames(&self) -> u64 {
        let ticks = u128::from(self.total_steps) * u128::from(self.ticks_per_step);
        ticks
            .div_ceil(u128::from(self.tempo))
            .min(u128::from(u64::MAX)) as u64
    }

    pub fn set_playing(&mut self, playing: bool) {
        if self.playing && !playing {
            self.silence();
        } else if playing && self.position >= self.total_steps {
            self.seek(0);
        }
        self.playing = playing;
    }

    /// Disable looping for offline bounce. The playhead stops at the last
    /// boundary and subsequent render calls drain the release envelopes.
    pub fn set_looping(&mut self, looping: bool) {
        self.looping = looping;
    }

    pub fn note_on(&mut self, track: usize, pitch: u8, velocity: u8) {
        self.note_off(track, pitch);
        self.trigger(
            track,
            NoteGate {
                pitch,
                remaining: None,
            },
            velocity,
        );
    }

    pub fn note_off(&mut self, track: usize, pitch: u8) {
        self.router.off(track, pitch);
        for v in &mut self.voices {
            if v.track == track
                && v.gate.pitch == pitch
                && v.gate.remaining.is_none()
                && !v.kind.one_shot()
            {
                v.envelope.releasing = true;
            }
        }
        if let Some(s) = self
            .soundfont
            .as_mut()
            .and_then(|f| f.samplers.get_mut(track))
        {
            s.synth.note_off(1, pitch.into());
        }
    }

    fn trigger(&mut self, track: usize, gate: NoteGate, velocity: u8) {
        if velocity == 0
            || gate.pitch > 127
            || self
                .project
                .as_ref()
                .and_then(|p| p.tracks.get(track))
                .is_some_and(|t| t.instrument == "audio")
        {
            return;
        }
        let Some(&Some(kind)) = self.instruments.get(track) else {
            return;
        };
        self.router
            .trigger(track, gate.pitch, velocity, gate.remaining);
        if kind == Instrument::Sf2 {
            if let Some(font) = self.soundfont.as_mut() {
                font.samplers[track].trigger(gate, velocity.min(127));
            }
            return;
        }
        if self.voices.len() == VOICES {
            // Prefer a fading voice, otherwise retire the oldest held one.
            let index = self
                .voices
                .iter()
                .position(|v| v.envelope.releasing)
                .unwrap_or(0);
            self.voices.remove(index);
        }
        self.seed = self
            .seed
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        self.voices.push(Voice::new(
            track, kind, gate, velocity, self.rate, self.seed,
        ));
    }

    fn begin_step(&mut self) {
        self.pending_step = false;
        let Some(project) = self.project.as_ref().map(Arc::clone) else {
            return;
        };
        for (index, track) in project.tracks.iter().take(MAX_TRACKS).enumerate() {
            if self.instruments[index].is_none() {
                continue;
            }
            for note in &track.notes {
                if note.step == self.position {
                    let gate = NoteGate {
                        pitch: note.pitch,
                        remaining: Some(note.length.max(1)),
                    };
                    self.trigger(index, gate, note.velocity);
                }
            }
        }
    }

    fn end_step(&mut self) {
        self.position += 1;
        if self.position >= self.total_steps {
            if self.looping {
                self.position = 0;
            } else {
                self.playing = false;
                self.phase = 0;
            }
        }
        for voice in &mut self.voices {
            if voice.gate.remaining.is_some()
                && !voice.kind.one_shot()
                && (!self.playing || voice.gate.end_step())
            {
                voice.envelope.releasing = true;
            }
        }
        if let Some(font) = self.soundfont.as_mut() {
            for sampler in &mut font.samplers {
                sampler.end_step(!self.playing);
            }
        }
        self.router.end_step(!self.playing);
        self.pending_step = self.playing;
    }

    fn mix(&mut self, samples: &mut [f32]) {
        let step = self.step();
        let Some(project) = &self.project else { return };
        let router = &mut self.router;
        router.prepare(
            step,
            self.master,
            project,
            &self.gain,
            self.instruments.map(|x| x.is_some()),
        );
        let start = router.offset();
        let end = start + samples.len();
        // Derive automation from the exact transport clock. Device callbacks
        // and disk blocks may split a curve at different sample positions.
        for (i, pos) in router.input.positions[start / 2..end / 2]
            .iter_mut()
            .enumerate()
        {
            *pos = if self.playing {
                self.position as f64
                    + (self.phase + i as u64 * self.tempo) as f64 / self.ticks_per_step as f64
            } else {
                step
            };
        }
        self.voices.retain_mut(|voice| {
            let out = &mut router.input.stems[voice.track].samples[start..end];
            for pair in out.chunks_exact_mut(2) {
                let [l, r] = voice.next();
                pair[0] += l;
                pair[1] += r;
                if voice.envelope.done() {
                    return false;
                }
            }
            true
        });
        if let Some(font) = self.soundfont.as_mut() {
            for (i, sampler) in font.samplers.iter_mut().enumerate() {
                if sampler.active {
                    sampler.mix(&mut router.input.stems[i].samples[start..end], [1., 1.]);
                }
            }
        }
        if self.playing {
            let now =
                (u64::from(self.position) * self.ticks_per_step + self.phase).div_ceil(self.tempo);
            for (i, t) in project.tracks.iter().take(MAX_TRACKS).enumerate() {
                if t.instrument != "audio" || self.instruments[i].is_none() {
                    continue;
                }
                let origin = (u64::from(t.audio.offset) * self.ticks_per_step).div_ceil(self.tempo);
                let Some(pos) = now.checked_sub(origin) else {
                    continue;
                };
                if let Some(src) = t.audio.pcm.get(pos as usize * 2..) {
                    let n = src.len().min(end - start);
                    router.input.stems[i].samples[start..start + n].copy_from_slice(&src[..n]);
                }
            }
        }
        router.commit(samples);
    }

    pub fn render(&mut self, interleaved_stereo: &mut [f32]) {
        interleaved_stereo.fill(0.0);
        let mut start = 0;
        let count = interleaved_stereo.len() / 2;
        while start < count {
            if self.playing && self.pending_step {
                self.begin_step();
            }
            let mut frames = (count - start).min(self.router.remaining_frames());
            if self.playing {
                let until_next = (self.ticks_per_step - self.phase).div_ceil(self.tempo);
                frames = frames.min(until_next as usize);
            }
            self.mix(&mut interleaved_stereo[2 * start..2 * (start + frames)]);
            start += frames;
            if self.playing {
                self.phase += frames as u64 * self.tempo;
                if self.phase >= self.ticks_per_step {
                    self.phase -= self.ticks_per_step;
                    self.end_step();
                }
            }
        }
        if let Some(p) = &self.project {
            self.mastering
                .process(&p.mastering, &mut interleaved_stereo[..count * 2]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Note;

    fn track(instrument: &str, step: u32) -> Track {
        Track {
            audio: Default::default(),
            uid: 0,
            instrument: instrument.into(),
            name: String::new(),
            volume: 1.0,
            pan: 0.0,
            mute: false,
            solo: false,
            notes: vec![Note {
                step,
                length: 1,
                pitch: 60,
                velocity: 100,
            }],
        }
    }

    fn project(tracks: Vec<Track>) -> Arc<Project> {
        Arc::new(Project {
            mix: Default::default(),
            mastering: Default::default(),
            bpm: 120.0,
            bars: 1,
            master: 1.0,
            tracks,
        })
    }

    fn sound(data: &[f32]) -> bool {
        data.iter().any(|x| x.abs() > 0.0001)
    }

    #[test]
    fn onset_and_loop_are_sample_accurate() {
        let mut engine = Engine::new(48000);
        engine.set_project(project(vec![track("keys", 1)]));
        engine.set_playing(true);
        let mut first = vec![1.0; 12000];
        engine.render(&mut first);
        assert_eq!(engine.step(), 1.0);
        assert!(!sound(&first));
        engine.render(&mut first);
        assert!(sound(&first));
        for _ in 2..16 {
            engine.render(&mut first);
        }
        assert_eq!(engine.step(), 0.0);
        engine.render(&mut first);
        assert!(!sound(&first));
        engine.render(&mut first);
        assert!(sound(&first));
        engine.seek(17);
        assert_eq!(engine.step(), 1.0);
        engine.render(&mut first);
        assert!(sound(&first));
    }

    #[test]
    fn render_is_independent_of_buffer_size_at_fractional_tempo() {
        let mut engine = Engine::new(44100);
        let mut p = project(vec![track("keys", 0), track("hat", 0)]);
        Arc::get_mut(&mut p).unwrap().bpm = 116.375;
        engine.set_project(p);
        engine.set_playing(true);
        let mut single = vec![0.0; 200000];
        engine.render(&mut single);
        let position = engine.step();
        engine.seek(0);
        let mut blocks = vec![0.0; single.len()];
        for chunk in blocks.chunks_mut(254) {
            engine.render(chunk);
        }
        assert_eq!(engine.step(), position);
        assert!(single == blocks);
        assert_eq!(
            engine.arrangement_frames(),
            (44100.0_f64 * 240.0 / 116.375).ceil() as u64
        );
    }

    #[test]
    fn bounce_stops_at_boundary_and_preserves_audible_release() {
        let mut engine = Engine::new(48000);
        engine.set_project(project(vec![track("pad", 15)]));
        engine.set_looping(false);
        engine.set_playing(true);
        let mut output = vec![0.0; engine.arrangement_frames() as usize * 2];
        engine.render(&mut output);
        assert!(sound(&output));
        engine.render(&mut output);
        assert!(sound(&output[..4096]));
        assert!(!sound(&output[180000..]));
        assert_eq!(engine.step(), 16.0);
    }

    #[test]
    fn live_voices_sound_and_release_while_transport_is_stopped() {
        let mut engine = Engine::new(48000);
        let mut output = vec![0.0; 48000 * 4];
        for name in ["kick", "snare", "hat", "bass", "keys", "pad", "lead"] {
            engine.set_project(project(vec![track(name, 0)]));
            engine.note_on(0, 60, 120);
            engine.render(&mut output[..8192]);
            assert!(sound(&output[..8192]), "{name} was silent");
            engine.note_off(0, 60);
            engine.render(&mut output);
            assert!(output.iter().all(|x| x.is_finite() && x.abs() <= 1.0));
            assert!(engine.voices.is_empty(), "{name} did not finish");
            assert_eq!(engine.step(), 0.0);
        }
    }

    #[test]
    fn solo_pan_and_mute_apply_to_existing_voices() {
        let mut left = track("bass", 0);
        left.pan = -1.0;
        let mut right = track("lead", 0);
        right.pan = 1.0;
        right.solo = true;
        let mut engine = Engine::new(48000);
        engine.set_project(project(vec![left, right]));
        engine.set_playing(true);
        let mut block = [0.0; 1024];
        engine.render(&mut block);
        assert!(sound(&block));
        assert!(block.chunks_exact(2).all(|p| p[0] == 0.0));
        let mut muted = track("lead", 0);
        muted.mute = true;
        engine.set_project(project(vec![track("bass", 0), muted]));
        engine.render(&mut block);
        assert!(!sound(&block));
    }

    #[test]
    fn voices_are_bounded_and_invalid_events_are_ignored() {
        let mut engine = Engine::new(48000);
        engine.set_project(project(vec![track("lead", 0), track("sf2", 0)]));
        engine.note_on(1, 60, 100);
        engine.note_on(1000, 60, 100);
        engine.note_on(0, 255, 100);
        engine.note_on(0, 60, 0);
        let mut block = [1.0; 2049];
        engine.render(&mut block);
        assert!(!sound(&block));
        let capacity = engine.voices.capacity();
        for _ in 0..3 {
            for pitch in 0..128 {
                engine.note_on(0, pitch, 127);
            }
        }
        assert_eq!(engine.voices.len(), VOICES);
        assert_eq!(engine.voices.capacity(), capacity);
        engine.render(&mut block);
        assert!(sound(&block));
        assert!(block.iter().all(|x| x.is_finite() && x.abs() <= 1.0));
        assert_eq!(block[2048], 0.0);
    }
}
