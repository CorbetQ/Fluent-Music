//! Diagnostic du transport entre le studio et le processus x64.
//! Ce contrôle bloquant doit être lancé hors du fil de rendu audio.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{ChildStdin, ChildStdout, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const FRAMES: usize = 128;
const SAMPLES: usize = 2 * FRAMES;
const WARMUP: usize = 4;
const RUNS: usize = 100;
const TIMEOUT: Duration = Duration::from_secs(6);

/// Run a single diagnostic with an overall deadline, including program exit.
/// The pipe operations may block, so keep the process handle on the caller's
/// side where a stalled helper can be terminated even during a read or write.
fn run<T: Send + 'static>(
    exe: &Path,
    mode: &'static str,
    deadline: Instant,
    task: fn(ChildStdin, ChildStdout) -> Result<T, String>,
) -> Result<T, String> {
    let mut command = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = command
        .arg(mode)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Impossible de démarrer la passerelle x64 ({mode}). {e}"))?;

    let result = (|| {
        let stdin = child
            .stdin
            .take()
            .ok_or("Entrée de la passerelle indisponible.")?;
        let stdout = child
            .stdout
            .take()
            .ok_or("Sortie de la passerelle indisponible.")?;
        let worker = thread::Builder::new()
            .name("bridge-check".into())
            .spawn(move || task(stdin, stdout))
            .map_err(|e| format!("Impossible de lancer le diagnostic. {e}"))?;
        let wait = || -> Result<(), String> {
            if Instant::now() >= deadline {
                return Err(format!(
                    "La passerelle x64 ne répond pas ({mode}, délai de 6 s)."
                ));
            }
            thread::sleep(Duration::from_millis(2));
            Ok(())
        };
        while !worker.is_finished() {
            wait()?;
        }
        let answer = worker.join().map_err(|_| "Diagnostic interrompu.")??;
        loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                if status.success() {
                    return Ok(answer);
                }
                return Err(format!("La passerelle x64 a échoué ({mode}, {status})."));
            }
            wait()?;
        }
    })();
    if result.is_err() && child.kill().is_ok() {
        let _ = child.wait();
    }
    result
}

fn check_arch(reader: impl Read) -> Result<(), String> {
    let mut reply = Vec::new();
    reader
        .take(128)
        .read_to_end(&mut reply)
        .map_err(|e| e.to_string())?;
    if reply == b"OK x86_64 stereo f32\n" || reply == b"OK x86_64 stereo f32\r\n" {
        Ok(())
    } else {
        Err(
            "Autotest incorrect. La passerelle doit annoncer x86_64 et le format stéréo f32."
                .into(),
        )
    }
}

fn measure(mut writer: impl Write, mut reader: impl Read) -> Result<(f64, f64), String> {
    let mut times = [Duration::ZERO; RUNS];
    let mut packet = [0u8; 8 + SAMPLES * 4];
    let mut reply = [0u8; 4 + SAMPLES * 4];
    packet[..4].copy_from_slice(&(FRAMES as u32).to_le_bytes());

    for block in 0..WARMUP + RUNS {
        let gain = [0.5_f32, 1.5, 0.0, 0.75][block % 4];
        packet[4..8].copy_from_slice(&gain.to_le_bytes());
        // Distinct channel signs and a moving ramp expose channel swaps,
        // repeated packets, incorrect interleaving and unexpected clipping.
        for (i, dst) in packet[8..].chunks_exact_mut(4).enumerate() {
            let magnitude = ((i / 2 + block) % FRAMES + 1) as f32 / FRAMES as f32;
            let value = if i % 2 == 0 { magnitude } else { -magnitude };
            dst.copy_from_slice(&value.to_le_bytes());
        }
        let start = Instant::now();
        writer
            .write_all(&packet)
            .and_then(|_| writer.flush())
            .and_then(|_| reader.read_exact(&mut reply))
            .map_err(|e| format!("Échange audio interrompu au bloc {}. {e}", block + 1))?;
        let elapsed = start.elapsed();
        if reply[..4] != packet[..4] {
            return Err("Nombre de trames incorrect dans la réponse x64.".into());
        }
        for (input, output) in packet[8..].chunks_exact(4).zip(reply[4..].chunks_exact(4)) {
            let x = f32::from_le_bytes(input.try_into().unwrap());
            let expected = (x * gain).clamp(-1.0, 1.0);
            if expected != f32::from_le_bytes(output.try_into().unwrap()) {
                return Err(format!(
                    "Gain ou ordre stéréo incorrect au bloc {}.",
                    block + 1
                ));
            }
        }
        if block >= WARMUP {
            times[block - WARMUP] = elapsed;
        }
    }
    drop(writer);
    if reader.read(&mut [0u8]).map_err(|e| e.to_string())? != 0 {
        return Err("Octets inattendus à la fin de la réponse x64.".into());
    }
    times.sort_unstable();
    let ms = |i: usize| times[i].as_secs_f64() * 1000.0;
    Ok(((ms(49) + ms(50)) * 0.5, ms(94)))
}

/// Check the exact helper supplied by the studio, without searching PATH.
pub fn check(exe: &Path) -> Result<String, String> {
    if !exe.is_file() {
        return Err(format!(
            "Passerelle x64 introuvable à l’emplacement {}.",
            exe.display()
        ));
    }
    let exe = exe
        .canonicalize()
        .map_err(|e| format!("Passerelle inaccessible. {e}"))?;
    let deadline = Instant::now() + TIMEOUT;
    run(&exe, "--self-test", deadline, |input, output| {
        drop(input);
        check_arch(output)
    })?;
    let (median, p95) = run(&exe, "--audio", deadline, measure)?;
    let fr = |value: f64| format!("{value:.3}").replace('.', ",");
    Ok(format!(
        "Passerelle x64 opérationnelle. Gain stéréo vérifié sur {RUNS} blocs de {FRAMES} trames. \
         Aller-retour entre processus de {} ms en médiane et {} ms au 95e centile. \
         Mesure sans plugin ni périphérique audio.",
        fr(median),
        fr(p95)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_a_real_x64_self_test_reply() {
        assert!(check_arch(&b"OK x86_64 stereo f32\n"[..]).is_ok());
        assert!(check_arch(&b"OK aarch64 stereo f32\n"[..]).is_err());
        assert!(check_arch(&b"OK x86_64 stereo f32\nextra"[..]).is_err());
        assert!(check(Path::new("")).is_err());
    }

    #[test]
    fn rejects_short_or_silent_replies() {
        assert!(measure(std::io::sink(), std::io::empty()).is_err());
        let mut silence = [0u8; 4 + SAMPLES * 4];
        silence[..4].copy_from_slice(&(FRAMES as u32).to_le_bytes());
        assert!(measure(std::io::sink(), &silence[..])
            .unwrap_err()
            .contains("Gain"));
    }
}
