//! The ARM64 render thread never talks to DLLs or waits for a pipe.
//! Each helper has a pipe worker and an independent process watchdog.
#[cfg(test)]
mod tests;

use std::{
    io::{Read, Write},
    os::windows::process::CommandExt,
    path::Path,
    process::{ChildStdout, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

const FRAMES: usize = 256;
const SAMPLES: usize = FRAMES * 2;
const DELAY: usize = 4;
const WAIT: Duration = Duration::from_secs(8);

#[derive(Default)]
pub struct Health {
    pub failed: AtomicBool,
    pub missed: AtomicU32,
    pub processed: AtomicU32,
}

#[derive(Clone, Copy)]
struct Block {
    id: u64,
    count: usize,
    samples: [f32; SAMPLES],
}
const EMPTY: Block = Block {
    id: 0,
    count: SAMPLES,
    samples: [0.; SAMPLES],
};

pub struct Host {
    pub name: String,
    tx: SyncSender<Block>,
    rx: Receiver<Block>,
    pub health: Arc<Health>,
    _lifetime: mpsc::Sender<()>,
}

fn read_name(output: &mut ChildStdout) -> Result<String, String> {
    let mut header = [0; 8];
    output
        .read_exact(&mut header)
        .map_err(|_| "La passerelle a quitté pendant le chargement.")?;
    let len = u32::from_le_bytes(header[4..].try_into().unwrap()) as usize;
    if len > 1024 || !matches!(&header[..4], b"FMFX" | b"FAIL") {
        return Err("Réponse de la passerelle non valide.".into());
    }
    let mut buf = vec![0; len];
    output.read_exact(&mut buf).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&buf).to_string();
    if &header[..4] == b"FAIL" {
        return Err(text);
    }
    Ok(text)
}

fn exchange(
    input: &mut impl Write,
    output: &mut impl Read,
    packet: &mut Block,
) -> std::io::Result<()> {
    let count = packet.count;
    let mut buf = [0u8; 4 + 4 * SAMPLES];
    let bytes = &mut buf[..4 + count * 4];
    let header = ((count / 2) as u32).to_le_bytes();
    bytes[..4].copy_from_slice(&header);
    for (dst, val) in bytes[4..].chunks_exact_mut(4).zip(packet.samples.iter()) {
        dst.copy_from_slice(&val.to_le_bytes());
    }
    input.write_all(bytes)?;
    input.flush()?;
    output.read_exact(bytes)?;
    if bytes[..4] != header {
        return Err(std::io::Error::other("Bloc audio x64 incorrect."));
    }
    for (src, val) in bytes[4..].chunks_exact(4).zip(packet.samples.iter_mut()) {
        *val = f32::from_le_bytes(src.try_into().unwrap());
        if !val.is_finite() {
            return Err(std::io::Error::other("Signal non fini."));
        }
    }
    Ok(())
}

pub fn mix(dry: f32, processed: f32, wet: f32) -> f32 {
    (dry * (1.0 - wet) + processed * wet).clamp(-1., 1.)
}

impl Host {
    pub fn open(path: &Path) -> Result<Self, String> {
        let exe = std::env::current_exe()
            .map_err(|e| e.to_string())?
            .with_file_name("fluent-bridge.exe");
        Self::start(&exe, path)
    }

    fn start(exe: &Path, path: &Path) -> Result<Self, String> {
        let mut child = Command::new(exe)
            .arg("--effect")
            .arg(path)
            .creation_flags(0x0800_0000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Passerelle x64 indisponible. {e}"))?;
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        let (tx, requests) = mpsc::sync_channel::<Block>(DELAY * 2);
        let (answers, rx) = mpsc::sync_channel(DELAY * 2);
        let (ready, loaded) = mpsc::channel();
        let (lifetime, stop) = mpsc::channel();
        let health = Arc::new(Health::default());
        let busy = Arc::new(AtomicBool::new(false));
        let exchanging = busy.clone();
        let status = health.clone();
        let worker = thread::spawn(move || {
            let name = read_name(&mut output);
            let ok = name.is_ok();
            if ready.send(name).is_err() || !ok {
                return;
            }
            while let Ok(mut block) = requests.recv() {
                exchanging.store(true, Relaxed);
                if exchange(&mut input, &mut output, &mut block).is_err() {
                    status.failed.store(true, Relaxed);
                    break;
                }
                status.processed.fetch_add(1, Relaxed);
                exchanging.store(false, Relaxed);
                if answers.send(block).is_err() {
                    break;
                }
            }
        });
        let status = health.clone();
        thread::spawn(move || {
            let mut last = 0;
            let mut changed = Instant::now();
            let mut closing = None;
            loop {
                if let Ok(Some(_)) = child.try_wait() {
                    status.failed.store(true, Relaxed);
                    break;
                }
                if closing.is_none() {
                    if stop
                        .recv_timeout(Duration::from_millis(100))
                        .is_err_and(|e| e == mpsc::RecvTimeoutError::Disconnected)
                        || worker.is_finished()
                    {
                        closing = Some(Instant::now());
                    }
                } else {
                    thread::sleep(Duration::from_millis(20));
                }
                let done = status.processed.load(Relaxed);
                if done != last || !busy.load(Relaxed) {
                    last = done;
                    changed = Instant::now();
                }
                // A stalled read must be interrupted even when the audio thread is still running.
                if changed.elapsed() > WAIT
                    || closing.is_some_and(|t| t.elapsed() > Duration::from_millis(750))
                {
                    status.failed.store(true, Relaxed);
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
            }
        });
        let name = loaded
            .recv_timeout(WAIT)
            .map_err(|_| "Délai dépassé pendant le chargement du plugin.")??;
        Ok(Self {
            name,
            tx,
            rx,
            health,
            _lifetime: lifetime,
        })
    }

    /// Synchronous, exact processing only on the offline export worker.
    pub fn offline(&self, samples: &mut [f32], wet: f32) -> Result<(), String> {
        for chunk in samples.chunks_mut(SAMPLES) {
            let mut packet = Block {
                count: chunk.len(),
                ..EMPTY
            };
            packet.samples[..chunk.len()].copy_from_slice(chunk);
            self.tx
                .try_send(packet)
                .map_err(|_| "La passerelle d’export ne répond plus.")?;
            let reply = self
                .rx
                .recv_timeout(WAIT)
                .map_err(|_| "L’effet a interrompu le rendu WAV.")?;
            for (dst, processed) in chunk.iter_mut().zip(reply.samples) {
                *dst = mix(*dst, processed, wet);
            }
        }
        Ok(())
    }
}

/// A fixed 1024-frame delay aligns the original with the processed signal.
/// A missed deadline plays the matching dry block, never an old effect result.
pub struct Live {
    host: Host,
    dry: [Block; DELAY],
    input: Block,
    current: Block,
    future: Option<Block>,
    offset: usize,
    seq: u64,
    pub wet: f32,
}

impl Live {
    pub fn new(host: Host, wet: f32) -> Box<Self> {
        Box::new(Self {
            host,
            dry: [EMPTY; DELAY],
            input: EMPTY,
            current: EMPTY,
            future: None,
            offset: 0,
            seq: 0,
            wet,
        })
    }

    fn advance(&mut self) {
        let idx = self.seq as usize % DELAY;
        self.input.id = self.seq;
        self.dry[idx] = self.input;
        let _ = self.host.tx.try_send(self.input);
        self.seq += 1;
        self.offset = 0;
        if self.seq < DELAY as u64 {
            return;
        }
        let expected = self.seq - DELAY as u64;
        self.current = self.dry[expected as usize % DELAY];
        for _ in 0..=DELAY * 2 {
            let packet = match self
                .future
                .take()
                .map(Ok)
                .unwrap_or_else(|| self.host.rx.try_recv())
            {
                Ok(p) => p,
                Err(TryRecvError::Disconnected) => {
                    self.host.health.failed.store(true, Relaxed);
                    return;
                }
                Err(TryRecvError::Empty) => break,
            };
            if packet.id < expected {
                continue;
            }
            if packet.id > expected {
                self.future = Some(packet);
                break;
            }
            for (dst, wet) in self.current.samples.iter_mut().zip(packet.samples) {
                *dst = mix(*dst, wet, self.wet);
            }
            return;
        }
        self.host.health.missed.fetch_add(1, Relaxed);
    }

    pub fn render(&mut self, data: &mut [f32]) {
        let mut at = 0;
        while at < data.len() {
            let n = (SAMPLES - self.offset).min(data.len() - at);
            let range = self.offset..self.offset + n;
            self.input.samples[range.clone()].copy_from_slice(&data[at..at + n]);
            data[at..at + n].copy_from_slice(&self.current.samples[range]);
            self.offset += n;
            at += n;
            if self.offset == SAMPLES {
                self.advance();
            }
        }
    }
}
