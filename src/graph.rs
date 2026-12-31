//! All tracks share one pipeline. Chaining effects doesn't add a buffer per plugin.
//! The audio callback never waits on the worker. Offline rendering uses the same
//! processing order without the queue or its alignment delay.
use crate::{
    effect::{Event, Host, FRAMES, SAMPLES},
    engine::limit,
    model::{Project, Slot},
};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicU32, Ordering::Relaxed},
    mpsc::{self, Receiver, Sender, SyncSender},
    Arc,
};
#[cfg(test)]
mod tests;
const TRACKS: usize = 32;
pub const DELAY: usize = 4;
const POOL: usize = DELAY * 2 + 2;
type Samples = [f32; SAMPLES];
const SILENCE: Samples = [0.; SAMPLES];

pub struct Node {
    pub config: Slot,
    pub host: Arc<Host>,
    last: Vec<f64>,
    was_active: bool,
}
impl Node {
    pub fn new(config: Slot, host: Arc<Host>) -> Self {
        let len = config.params.len();
        Self {
            config,
            host,
            last: vec![f64::NAN; len],
            was_active: true,
        }
    }
    fn run(
        &mut self,
        data: &mut [f32],
        step: f64,
        notes: &[Event],
        active: bool,
        events: &mut Vec<Event>,
    ) -> Result<(), String> {
        let s = &self.config;
        let active = active && s.enabled;
        events.clear();
        if s.instrument && self.was_active && !active {
            events.push(Event {
                kind: 4,
                ..Default::default()
            });
        }
        self.was_active = active;
        for (p, last) in s.params.iter().zip(&mut self.last) {
            let value = p.at(step).clamp(0., 1.);
            if value != *last {
                events.push(Event {
                    kind: 3,
                    id: p.id,
                    value,
                    offset: 0,
                });
                *last = value;
            }
        }
        if active && s.instrument {
            events.extend_from_slice(notes);
        }
        self.host
            .process(data, events, if active { s.wet() } else { 0. })
    }
}

pub struct Stem {
    pub samples: Samples,
    uid: u32,
    gain: [f32; 2],
    active: bool,
    notes: Vec<Event>,
}
impl Stem {
    fn new() -> Self {
        Self {
            samples: SILENCE,
            uid: 0,
            gain: [0.; 2],
            active: false,
            notes: Vec::with_capacity(320),
        }
    }
}
pub struct Frame {
    project: Option<Arc<Project>>,
    reset_mixer: bool,
    pub positions: [f64; FRAMES],
    pub stems: Vec<Stem>,
    len: usize,
    step: f64,
    master: f32,
    seq: u64,
    count: usize,
    sum: Samples,
}
impl Frame {
    fn new() -> Box<Self> {
        Box::new(Self {
            project: None,
            reset_mixer: false,
            positions: [0.; FRAMES],
            stems: (0..TRACKS).map(|_| Stem::new()).collect(),
            len: 0,
            step: 0.,
            master: 1.,
            seq: 0,
            count: 0,
            sum: SILENCE,
        })
    }
    fn clear(&mut self) {
        self.len = 0;
        self.reset_mixer = false;
        self.project = None;
        for s in &mut self.stems {
            s.samples.fill(0.);
            s.notes.clear();
            s.uid = 0;
        }
        self.sum.fill(0.);
    }
    fn mixdown(&mut self) {
        self.sum.fill(0.);
        for s in self.stems[..self.count].iter().filter(|s| s.active) {
            for (i, (dst, x)) in self.sum[..self.len]
                .iter_mut()
                .zip(s.samples.iter())
                .enumerate()
            {
                *dst += *x * s.gain[i % 2];
            }
        }
        for x in &mut self.sum[..self.len] {
            *x = limit(*x * self.master);
        }
    }
}

struct Processor {
    mixer: Box<crate::mixer::Mixer>,
    stems: Option<crate::stems::Writer>,
    nodes: Vec<Node>,
    events: Vec<Event>,
}
impl Processor {
    fn new(nodes: Vec<Node>) -> Self {
        Self {
            nodes,
            events: Vec::with_capacity(640),
            mixer: Box::new(crate::mixer::Mixer::new()),
            stems: None,
        }
    }
    fn run(&mut self, frame: &mut Frame, live: bool) -> Result<(), String> {
        for stem in &mut frame.stems[..frame.count] {
            if stem.uid == 0 {
                continue;
            }
            for instrument in [true, false] {
                for n in self
                    .nodes
                    .iter_mut()
                    .filter(|n| n.config.bus == stem.uid && n.config.instrument == instrument)
                {
                    let result = n.run(
                        &mut stem.samples[..frame.len],
                        frame.step,
                        &stem.notes,
                        stem.active,
                        &mut self.events,
                    );
                    // Failed exchanges leave the input untouched. Preserve all remaining notes and buses.
                    if !live {
                        result?;
                    }
                }
            }
        }
        if frame.reset_mixer {
            self.mixer.reset();
        }
        if let Some(p) = frame.project.as_ref().filter(|p| {
            self.stems.is_some()
                || !p.mix.tracks.is_empty()
                || p.mastering.enabled
                || p.tracks.iter().any(|t| t.instrument == "audio")
        }) {
            self.mixer.begin();
            for s in &mut frame.stems[..frame.count] {
                if s.active {
                    let samples = &mut s.samples[..frame.len];
                    for (i, x) in samples.iter_mut().enumerate() {
                        *x *= s.gain[i % 2];
                    }
                    self.mixer
                        .track_timed(&p.mix, s.uid, &frame.positions, samples);
                }
            }
            let out = &mut frame.sum[..frame.len];
            self.mixer.finish(&p.mix, out);
            if let Some(writer) = &mut self.stems {
                writer
                    .block(&self.mixer, frame.len)
                    .map_err(|e| e.to_string())?;
                return Ok(());
            }
            for x in out {
                *x *= frame.master;
            }
        } else {
            frame.mixdown();
        }
        for n in self.nodes.iter_mut().filter(|n| n.config.bus == 0) {
            let result = n.run(
                &mut frame.sum[..frame.len],
                frame.step,
                &[],
                true,
                &mut self.events,
            );
            if !live {
                result?;
            }
        }
        Ok(())
    }
}

pub struct Control {
    pub nodes: Sender<Vec<Node>>,
    pub missed: Arc<AtomicU32>,
}
struct Live {
    tx: SyncSender<Box<Frame>>,
    rx: Receiver<Box<Frame>>,
    pool: Vec<Box<Frame>>,
    future: Option<Box<Frame>>,
    dry: [Samples; DELAY],
    current: Samples,
    seq: u64,
    missed: Arc<AtomicU32>,
    dropped: bool,
    valid_from: u64,
    #[cfg(test)]
    completed: Arc<std::sync::atomic::AtomicUsize>,
}
impl Live {
    fn advance(&mut self, input: &mut Box<Frame>) {
        let idx = self.seq as usize % DELAY;
        input.seq = self.seq;
        // Never leak muted groups or bypass gain automation during a late reply.
        if input.project.as_ref().is_some_and(|p| p.mix.active()) {
            input.sum.fill(0.);
        } else {
            input.mixdown();
        }
        self.dry[idx] = input.sum;
        if self.dropped {
            for stem in &mut input.stems[..input.count] {
                if stem.notes.len() >= 320 {
                    stem.notes.clear();
                }
                stem.notes.insert(
                    0,
                    Event {
                        kind: 4,
                        ..Default::default()
                    },
                );
            }
        }
        self.dropped = true;
        if let Some(empty) = self.pool.pop() {
            let full = std::mem::replace(input, empty);
            match self.tx.try_send(full) {
                Ok(()) => self.dropped = false,
                Err(mpsc::TrySendError::Full(f) | mpsc::TrySendError::Disconnected(f)) => {
                    self.pool.push(f)
                }
            }
        }
        input.clear();
        self.seq += 1;
    }

    // Choose the result only when WASAPI actually needs its first sample.
    // A reply arriving between adjacent device callbacks is still on time.
    fn select_output(&mut self) {
        if self.seq < self.valid_from + DELAY as u64 {
            return;
        }
        let expected = self.seq - DELAY as u64;
        self.current = self.dry[expected as usize % DELAY];
        for _ in 0..POOL {
            let Some(reply) = self.future.take().or_else(|| self.rx.try_recv().ok()) else {
                break;
            };
            if reply.seq > expected {
                self.future = Some(reply);
                break;
            }
            let matches = reply.seq == expected;
            if matches {
                self.current = reply.sum;
            }
            self.pool.push(reply);
            if matches {
                return;
            }
        }
        self.missed.fetch_add(1, Relaxed);
    }
}
enum Mode {
    Live(Box<Live>),
    Offline(Processor),
}
pub struct Router {
    pub input: Box<Frame>,
    mode: Mode,
    remaining: Vec<[u32; 128]>,
    pub error: Option<String>,
}
impl Router {
    fn new(mode: Mode) -> Box<Self> {
        Box::new(Self {
            input: Frame::new(),
            mode,
            remaining: vec![[0; 128]; TRACKS],
            error: None,
        })
    }
    pub fn native() -> Box<Self> {
        Self::new(Mode::Offline(Processor::new(Vec::new())))
    }
    pub fn live(nodes: Vec<Node>) -> (Box<Self>, Control) {
        let (tx, requests) = mpsc::sync_channel::<Box<Frame>>(DELAY + 1);
        let (answers, rx) = mpsc::sync_channel(POOL);
        let (configure, config) = mpsc::channel();
        let missed = Arc::new(AtomicU32::new(0));
        #[cfg(test)]
        let completed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        #[cfg(test)]
        let done = completed.clone();
        std::thread::spawn(move || {
            let mut processor = Processor::new(nodes);
            while let Ok(mut frame) = requests.recv() {
                for nodes in config.try_iter() {
                    processor.nodes = nodes;
                }
                let _ = processor.run(&mut frame, true);
                if answers.send(frame).is_err() {
                    break;
                }
                #[cfg(test)]
                done.fetch_add(1, Relaxed);
            }
        });
        let pipe = Live {
            tx,
            rx,
            pool: (0..POOL).map(|_| Frame::new()).collect(),
            future: None,
            dry: [SILENCE; DELAY],
            current: SILENCE,
            seq: 0,
            missed: missed.clone(),
            dropped: false,
            valid_from: 0,
            #[cfg(test)]
            completed,
        };
        (
            Self::new(Mode::Live(Box::new(pipe))),
            Control {
                nodes: configure,
                missed,
            },
        )
    }
    pub fn offline(list: Vec<(Slot, PathBuf)>) -> Result<Box<Self>, String> {
        let mut nodes = vec![];
        for (slot, path) in list {
            let host = Host::open(&path, slot.instrument)?;
            if host.name != slot.name && !host.name.is_empty() {
                return Err("Le module chargé pour l’export a changé.".into());
            }
            nodes.push(Node::new(slot, host));
        }
        Ok(Self::new(Mode::Offline(Processor::new(nodes))))
    }
    pub fn live_mode(&self) -> bool {
        matches!(self.mode, Mode::Live(_))
    }
    pub fn stems(&mut self) -> &mut Option<crate::stems::Writer> {
        match &mut self.mode {
            Mode::Offline(processor) => &mut processor.stems,
            _ => unreachable!("Offline only"),
        }
    }
    pub fn remaining_frames(&self) -> usize {
        FRAMES - self.input.len / 2
    }
    pub fn offset(&self) -> usize {
        self.input.len
    }
    pub fn prepare(
        &mut self,
        step: f64,
        master: f32,
        p: &Arc<Project>,
        gains: &[[f32; 2]; TRACKS],
        active: [bool; TRACKS],
    ) {
        if self.input.len == 0 {
            self.input.step = step;
            self.input.project = Some(p.clone());
            self.input.master = master;
        }
        self.input.count = p.tracks.len().min(TRACKS);
        for (i, t) in p.tracks.iter().take(TRACKS).enumerate() {
            let s = &mut self.input.stems[i];

            s.uid = t.uid;
            s.gain = gains[i];
            s.active = active[i];
        }
    }
    pub fn commit(&mut self, out: &mut [f32]) {
        let start = self.input.len;
        self.input.len += out.len();
        match &mut self.mode {
            Mode::Live(live) => {
                if start == 0 {
                    live.select_output();
                }
                out.copy_from_slice(&live.current[start..self.input.len]);
                if self.input.len == SAMPLES {
                    live.advance(&mut self.input);
                }
            }
            Mode::Offline(processor) => {
                if self.error.is_none() {
                    self.error = processor.run(&mut self.input, false).err();
                }
                out.copy_from_slice(&self.input.sum[..out.len()]);
                self.input.clear();
            }
        }
    }
    fn note(&mut self, idx: usize, kind: u32, key: u8, vel: u8) {
        let Some(stem) = self.input.stems.get_mut(idx) else {
            return;
        };
        let offset = (self.input.len / 2) as u32;
        if stem.notes.len() >= 319 {
            stem.notes.clear();
            stem.notes.push(Event {
                offset,
                kind: 4,
                ..Default::default()
            });
        }
        stem.notes.push(Event {
            offset,
            kind,
            id: key.into(),
            value: vel.min(127) as f64 / 127.,
        });
    }
    pub fn trigger(&mut self, idx: usize, key: u8, vel: u8, length: Option<u32>) {
        if idx >= TRACKS || key > 127 {
            return;
        }
        if self.remaining[idx][key as usize] > 0 {
            self.note(idx, 2, key, 0);
        }
        self.remaining[idx][key as usize] = length.unwrap_or(u32::MAX);
        self.note(idx, 1, key, vel);
    }
    pub fn off(&mut self, idx: usize, key: u8) {
        if idx < TRACKS && key <= 127 && self.remaining[idx][key as usize] == u32::MAX {
            self.remaining[idx][key as usize] = 0;
            self.note(idx, 2, key, 0);
        }
    }
    pub fn end_step(&mut self, stop: bool) {
        for i in 0..TRACKS {
            for k in 0..128 {
                let left = self.remaining[i][k];
                if left > 0 && left < u32::MAX {
                    self.remaining[i][k] = if stop { 0 } else { left - 1 };
                    if stop || left == 1 {
                        self.note(i, 2, k as u8, 0);
                    }
                }
            }
        }
    }
    pub fn reset(&mut self) {
        // Ignore queued blocks from before a seek, including any late replies.
        if let Mode::Live(live) = &mut self.mode {
            live.current = SILENCE;
            live.valid_from = live.seq;
        }
        self.input.clear();
        self.input.reset_mixer = true;
        self.remaining.fill([0; 128]);
        for i in 0..TRACKS {
            self.note(i, 4, 0, 0);
        }
    }
}
