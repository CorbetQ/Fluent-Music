//! Synchronous transport used exclusively by the graph worker and offline bounce.
//! The process monitor can terminate a blocked child without locking its pipes.
use crate::model::Parameter;
use std::{
    io::{self, BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
    process::{ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
const WAIT: Duration = Duration::from_secs(8);
pub const FRAMES: usize = 128;
pub const SAMPLES: usize = FRAMES * 2;

#[derive(Clone, Copy, Debug, Default)]
pub struct Event {
    pub offset: u32,
    pub kind: u32,
    pub id: u32,
    pub value: f64,
}
pub fn mix(dry: f32, processed: f32, wet: f32) -> f32 {
    (dry * (1. - wet) + processed * wet).clamp(-1., 1.)
}
pub struct Host {
    pub name: String,
    pub path: PathBuf,
    pub params: Vec<Parameter>,
    pipes: Mutex<Pipes>,
    pub failed: Arc<AtomicBool>,
    updates: Mutex<Vec<(u32, f64)>>,
    pub errors: Mutex<Option<String>>,
    clock: Arc<AtomicU64>,
    gui: AtomicBool,
    _lifetime: mpsc::Sender<()>,
}
struct Pipes {
    input: BufWriter<ChildStdin>,
    output: BufReader<ChildStdout>,
}
fn bytes<const N: usize>(r: &mut impl Read) -> io::Result<[u8; N]> {
    let mut a = [0u8; N];
    r.read_exact(&mut a)?;
    Ok(a)
}
fn number(r: &mut impl Read) -> io::Result<u32> {
    Ok(u32::from_le_bytes(bytes(r)?))
}
fn normalized(r: &mut impl Read) -> io::Result<f64> {
    let x = f64::from_le_bytes(bytes(r)?);
    if !(0.0..=1.0).contains(&x) {
        return Err(io::Error::other("Paramètre hors plage."));
    }
    Ok(x)
}
fn label(r: &mut impl Read) -> io::Result<String> {
    let n = number(r)? as usize;
    if n > 1024 {
        return Err(io::Error::other("Nom de plugin non valide."));
    }
    let mut buffer = vec![0; n];
    r.read_exact(&mut buffer)?;
    String::from_utf8(buffer).map_err(io::Error::other)
}
fn hello(r: &mut impl Read) -> io::Result<(String, Vec<Parameter>)> {
    let tag = bytes::<4>(r)?;
    if &tag == b"FAIL" {
        return Err(io::Error::other(label(r)?));
    }
    if &tag != b"FM03" {
        return Err(io::Error::other("Version de passerelle incompatible."));
    }
    let name = label(r)?;
    let count = number(r)?;
    if count > 256 {
        return Err(io::Error::other("Trop de paramètres."));
    }
    let mut params = Vec::<Parameter>::new();
    for _ in 0..count {
        let id = number(r)?;
        let value = normalized(r)?;
        let name = label(r)?;
        if !params.iter().any(|p| p.id == id) {
            params.push(Parameter {
                id,
                value,
                name,
                points: vec![],
            });
        }
    }
    Ok((name, params))
}

fn exchange(
    input: &mut impl Write,
    output: &mut impl Read,
    samples: &mut [f32],
    events: &[Event],
    wet: f32,
    updates: &Mutex<Vec<(u32, f64)>>,
) -> io::Result<()> {
    if samples.is_empty() || samples.len() > SAMPLES || samples.len() % 2 != 0 || events.len() > 640
    {
        return Err(io::Error::other("Taille de bloc incorrecte."));
    }
    let frames = (samples.len() / 2) as u32;
    input.write_all(&frames.to_le_bytes())?;
    input.write_all(&(events.len() as u32).to_le_bytes())?;
    for e in events {
        input.write_all(&e.offset.to_le_bytes())?;
        input.write_all(&e.kind.to_le_bytes())?;
        input.write_all(&e.id.to_le_bytes())?;
        input.write_all(&e.value.to_le_bytes())?;
    }
    let mut data = [0u8; SAMPLES * 4];
    let b = &mut data[..samples.len() * 4];
    for (a, x) in b.chunks_exact_mut(4).zip(samples.iter()) {
        a.copy_from_slice(&x.to_le_bytes());
    }
    input.write_all(b)?;
    input.flush()?;
    if number(output)? != frames {
        return Err(io::Error::other("Trames x64 incorrectes."));
    }
    output.read_exact(b)?;
    for src in b.chunks_exact(4) {
        if !f32::from_le_bytes(src.try_into().unwrap()).is_finite() {
            return Err(io::Error::other("Signal non fini."));
        }
    }
    read_changes(output, updates)?;
    for (src, x) in b.chunks_exact(4).zip(samples) {
        *x = mix(*x, f32::from_le_bytes(src.try_into().unwrap()), wet);
    }
    Ok(())
}

fn read_changes(output: &mut impl Read, updates: &Mutex<Vec<(u32, f64)>>) -> io::Result<()> {
    let count = number(output)?;
    if count > 256 {
        return Err(io::Error::other("Nombre de paramètres x64 incorrect."));
    }
    for _ in 0..count {
        let id = number(output)?;
        let val = normalized(output)?;
        let mut queue = updates.lock().unwrap();
        if let Some(item) = queue.iter_mut().find(|p| p.0 == id) {
            item.1 = val;
        } else if queue.len() < 256 {
            queue.push((id, val));
        }
    }
    Ok(())
}
impl Host {
    pub fn open(path: &Path, instrument: bool) -> Result<Arc<Self>, String> {
        #[cfg(test)]
        if let Some(exe) = std::env::var_os("FLUENT_TEST_BRIDGE") {
            return Self::start(Path::new(&exe), path, instrument);
        }
        let exe = std::env::current_exe()
            .map_err(|e| e.to_string())?
            .with_file_name("fluent-bridge.exe");
        Self::start(&exe, path, instrument)
    }
    fn start(exe: &Path, path: &Path, instrument: bool) -> Result<Arc<Self>, String> {
        let mut command = Command::new(exe);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let mut child = command
            .arg(if instrument {
                "--instrument"
            } else {
                "--effect"
            })
            .arg(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Passerelle x64 indisponible. {e}"))?;
        let mut pipes = Pipes {
            input: BufWriter::new(child.stdin.take().unwrap()),
            output: BufReader::new(child.stdout.take().unwrap()),
        };
        let (lifetime, stop) = mpsc::channel();
        let clock = Arc::new(AtomicU64::new(1));
        let progress = clock.clone();
        let failed = Arc::new(AtomicBool::new(false));
        let state = failed.clone();
        thread::spawn(move || {
            let mut last = 1;
            let mut changed = Instant::now();
            let mut closing = None;
            loop {
                if let Ok(Some(_)) = child.try_wait() {
                    state.store(true, Relaxed);
                    break;
                }
                if closing.is_none() {
                    if matches!(
                        stop.recv_timeout(Duration::from_millis(80)),
                        Err(mpsc::RecvTimeoutError::Disconnected)
                    ) {
                        closing = Some(Instant::now());
                    }
                } else {
                    thread::sleep(Duration::from_millis(20));
                }
                let tick = progress.load(Relaxed);
                if tick != last || tick % 2 == 0 {
                    changed = Instant::now();
                    last = tick;
                }
                if changed.elapsed() > WAIT
                    || closing.is_some_and(|t| t.elapsed() > Duration::from_millis(750))
                {
                    state.store(true, Relaxed);
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
            }
        });
        let (name, params) = hello(&mut pipes.output)
            .map_err(|e| format!("Chargement du module impossible. {e}"))?;
        clock.fetch_add(1, Relaxed);
        Ok(Arc::new(Self {
            name,
            params,
            path: path.to_owned(),
            pipes: Mutex::new(pipes),
            failed,
            clock,
            updates: Mutex::new(vec![]),
            errors: Mutex::default(),
            gui: AtomicBool::new(false),
            _lifetime: lifetime,
        }))
    }
    pub fn take_changes(&self) -> Vec<(u32, f64)> {
        std::mem::take(&mut *self.updates.lock().unwrap())
    }
    pub fn process(&self, samples: &mut [f32], events: &[Event], wet: f32) -> Result<(), String> {
        if self.failed.load(Relaxed) {
            return Err(format!("{} indisponible.", self.name));
        }
        let mut pipes = self.pipes.lock().unwrap();
        let Pipes { input, output } = &mut *pipes;
        self.clock.fetch_add(1, Relaxed);
        let result = exchange(input, output, samples, events, wet, &self.updates);
        self.clock.fetch_add(1, Relaxed);
        result.map_err(|e| {
            self.failed.store(true, Relaxed);
            format!("{} · interruption du traitement. {e}", self.name)
        })
    }
    pub fn editor(&self, action: u8) -> Result<(), String> {
        let mut pipes = self.pipes.lock().unwrap();
        let Pipes { input, output } = &mut *pipes;
        self.clock.fetch_add(1, Relaxed);
        let result = input
            .write_all(&[0, 0, 0, 0, action])
            .and_then(|_| input.flush())
            .and_then(|_| label(output))
            .and_then(|msg| read_changes(output, &self.updates).map(|_| msg));
        self.clock.fetch_add(1, Relaxed);
        let error = result.map_err(|e| {
            self.failed.store(true, Relaxed);
            e.to_string()
        })?;
        if !error.is_empty() {
            return Err(error);
        }
        Ok(())
    }
    pub fn show(self: &Arc<Self>) {
        let host = self.clone();
        thread::spawn(move || {
            if let Err(e) = host.editor(1) {
                *host.errors.lock().unwrap() = Some(e);
                return;
            }
            if host.gui.swap(true, Relaxed) {
                return;
            }
            // Wake the message pump even if WASAPI is unavailable.
            let weak = Arc::downgrade(&host);
            drop(host);
            let mut last = 0;
            loop {
                thread::sleep(Duration::from_millis(20));
                let Some(host) = weak.upgrade() else {
                    break;
                };
                if host.failed.load(Relaxed) {
                    break;
                }
                let tick = host.clock.load(Relaxed);
                if last == tick && tick % 2 == 0 && host.editor(0).is_err() {
                    break;
                }
                last = host.clock.load(Relaxed);
            }
        });
    }
}
#[cfg(test)]
mod tests;
