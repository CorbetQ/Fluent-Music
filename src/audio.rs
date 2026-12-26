use crate::engine::{Engine, PreparedSoundFont};
use crate::model::Project;
use std::{
    sync::{
        atomic::{AtomicU32, AtomicU64, Ordering::Relaxed},
        mpsc::{self, Receiver, Sender, TryRecvError},
        Arc,
    },
    thread,
    time::Duration,
};
use windows::Win32::{Media::Audio::*, System::Com::*};
pub const RATE: u32 = 48_000;
pub enum Command {
    Effect(Option<Box<crate::effect::Live>>),
    Wet(f32),
    Project(Arc<Project>),
    Preview(Arc<Project>),
    Font(Option<PreparedSoundFont>),
    Play(bool),
    Seek(u32),
    Loop(bool),
    On(usize, u8, u8),
    Off(usize, u8),
}
#[derive(Default)]
pub struct Meter {
    pub step: AtomicU64,
    pub left: AtomicU32,
    pub right: AtomicU32,
    pub buffer_frames: AtomicU32,
    pub stream_latency_us: AtomicU64,
}
pub struct Output {
    pub tx: Sender<Command>,
    pub meter: Arc<Meter>,
    pub events: Receiver<String>,
}
impl Output {
    pub fn start() -> Self {
        let (tx, rx) = mpsc::channel();
        let (events_tx, events) = mpsc::channel();
        let meter = Arc::new(Meter::default());
        let published = meter.clone();
        thread::spawn(move || {
            // COM objects are created, used and released on the render thread.
            unsafe {
                if let Err(e) = CoInitializeEx(None, COINIT_MULTITHREADED).ok() {
                    let _ = events_tx.send(e.to_string());
                    return;
                }
                let mut synth = Engine::new(RATE);
                let mut fx = None;
                let mut preview = Engine::new(RATE);
                preview.set_looping(false);
                let (retire, retired) = mpsc::channel::<PreparedSoundFont>();
                thread::spawn(move || {
                    while let Ok(old) = retired.recv() {
                        drop(old);
                    }
                });
                loop {
                    match stream(
                        &rx,
                        &mut fx,
                        &mut synth,
                        &mut preview,
                        &published,
                        &events_tx,
                        &retire,
                    ) {
                        Ok(()) => break,
                        Err(err) => {
                            let _ = events_tx.send(format!("Sortie indisponible · {err}"));
                            for _ in 0..50 {
                                if !commands(&rx, &mut fx, &mut synth, &mut preview, &retire) {
                                    CoUninitialize();
                                    return;
                                }
                                thread::sleep(Duration::from_millis(40));
                            }
                        }
                    }
                }
                CoUninitialize();
            }
        });
        Self { tx, meter, events }
    }
}
fn commands(
    rx: &Receiver<Command>,
    fx: &mut Option<Box<crate::effect::Live>>,
    s: &mut Engine,
    preview: &mut Engine,
    retire: &Sender<PreparedSoundFont>,
) -> bool {
    for _ in 0..128 {
        match rx.try_recv() {
            Ok(Command::Effect(host)) => *fx = host,
            Ok(Command::Wet(wet)) => {
                if let Some(host) = fx.as_mut() {
                    host.wet = wet;
                }
            }
            Ok(Command::Project(p)) => s.set_project(p),
            Ok(Command::Preview(p)) => {
                preview.set_project(p);
                preview.seek(0);
                preview.set_playing(true);
            }
            Ok(Command::Font(f)) => {
                if let Some(old) = s.set_soundfont(f) {
                    let _ = retire.send(old);
                }
            }
            Ok(Command::Play(b)) => s.set_playing(b),
            Ok(Command::Seek(n)) => s.seek(n),
            Ok(Command::Loop(b)) => s.set_looping(b),
            Ok(Command::On(t, p, v)) => s.note_on(t, p, v),
            Ok(Command::Off(t, p)) => s.note_off(t, p),
            Err(TryRecvError::Disconnected) => return false,
            Err(TryRecvError::Empty) => break,
        }
    }
    true
}
unsafe fn stream(
    rx: &Receiver<Command>,
    fx: &mut Option<Box<crate::effect::Live>>,
    s: &mut Engine,
    preview: &mut Engine,
    meter: &Meter,
    events: &Sender<String>,
    retire: &Sender<PreparedSoundFont>,
) -> windows::core::Result<()> {
    let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    let device = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
    let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
    let format = WAVEFORMATEX {
        wFormatTag: 3,
        nChannels: 2,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 8,
        nBlockAlign: 8,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    client.Initialize(
        AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
        300_000,
        0,
        &format,
        None,
    )?;
    let size = client.GetBufferSize()?;
    meter.buffer_frames.store(size, Relaxed);
    // GetStreamLatency is expressed in 100 ns units. This is the driver's
    // estimate for the stream, not measured physical input-to-output latency.
    let latency = client.GetStreamLatency().unwrap_or_default().max(0) as u64;
    meter.stream_latency_us.store(latency / 10, Relaxed);
    let sink: IAudioRenderClient = client.GetService()?;
    sink.GetBuffer(size)?;
    sink.ReleaseBuffer(size, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)?;
    client.Start()?;
    let _ = events.send(String::new());
    let mut peaks = [0.0_f32; 2];
    let mut buffer = vec![0.0_f32; size as usize * 2];
    while commands(rx, fx, s, preview, retire) {
        let n = size.saturating_sub(client.GetCurrentPadding()?);
        if n > 0 {
            // WASAPI guarantees a writable interleaved buffer until ReleaseBuffer.
            let dst =
                std::slice::from_raw_parts_mut(sink.GetBuffer(n)? as *mut f32, n as usize * 2);
            s.render(dst);
            if let Some(host) = fx.as_mut() {
                host.render(dst);
            }
            preview.render(&mut buffer[..dst.len()]);
            for (sample, add) in dst.iter_mut().zip(&buffer) {
                *sample = (*sample + add).clamp(-1., 1.);
            }
            for channel in 0..2 {
                peaks[channel] = dst
                    .iter()
                    .skip(channel)
                    .step_by(2)
                    .fold(peaks[channel] * 0.89, |p, x| p.max(x.abs()));
            }
            sink.ReleaseBuffer(n, 0)?;
            meter.step.store(s.step().to_bits(), Relaxed);
            meter.left.store(peaks[0].to_bits(), Relaxed);
            meter.right.store(peaks[1].to_bits(), Relaxed);
        }
        thread::sleep(Duration::from_millis(2));
    }
    client.Stop()
}
