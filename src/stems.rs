//! Synchronous offline tap. Float WAV preserves headroom and the ability
//! to reconstruct the pre-master mix from independent tracks and FX returns.
use crate::{mixer::Mixer, model::Project};
use std::{
    fs::File,
    io::{self, BufWriter, Seek, SeekFrom, Write},
    path::Path,
};

const HEADER: usize = 56;
struct Part {
    uid: Option<u32>,
    output: BufWriter<File>,
}
pub struct Writer {
    parts: Vec<Part>,
    frames: usize,
    last: usize,
    arrangement: usize,
}
fn header(frames: usize) -> Vec<u8> {
    let bytes = (frames * 8) as u32;
    let mut h = b"RIFF".to_vec();
    h.extend((48 + bytes).to_le_bytes());
    h.extend(b"WAVEfmt ");
    h.extend(16u32.to_le_bytes());
    h.extend(3u16.to_le_bytes());
    h.extend(2u16.to_le_bytes());
    h.extend(48000u32.to_le_bytes());
    h.extend(384000u32.to_le_bytes());
    h.extend(8u16.to_le_bytes());
    h.extend(32u16.to_le_bytes());
    h.extend(b"fact");
    h.extend(4u32.to_le_bytes());
    h.extend((frames as u32).to_le_bytes());
    h.extend(b"data");
    h.extend(bytes.to_le_bytes());
    h
}
impl Writer {
    pub fn new(dir: &Path, p: &Project, arrangement: usize) -> io::Result<Self> {
        let mut parts = vec![];
        let mut add = |name: String, uid: Option<u32>| -> io::Result<()> {
            let mut output = BufWriter::new(File::create_new(dir.join(name))?);
            output.write_all(&[0; HEADER])?;
            parts.push(Part { uid, output });
            Ok(())
        };
        for (i, t) in p.tracks.iter().enumerate() {
            if t.uid == 0 {
                return Err(io::Error::other("Identifiant de piste manquant."));
            }
            let name: String = t
                .name
                .chars()
                .take(60)
                .map(|c| {
                    if c.is_alphanumeric() || " -_".contains(c) {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            add(format!("{:02} - {name}.wav", i + 1), Some(t.uid))?;
        }
        add("A - Reverb.wav".into(), None)?;
        add("B - Delay.wav".into(), None)?;
        Ok(Self {
            parts,
            frames: 0,
            last: arrangement,
            arrangement,
        })
    }
    pub fn block(&mut self, mixer: &Mixer, len: usize) -> io::Result<()> {
        let track_count = self.parts.len() - 2;
        for (i, part) in self.parts.iter_mut().enumerate() {
            let data = match part.uid {
                Some(uid) => mixer.stem(uid),
                None => mixer.returns(i - track_count),
            };
            for (k, &x) in data.iter().take(len).enumerate() {
                let frame = self.frames + k / 2;
                let scale =
                    (self.arrangement + crate::wav::MAX_TAIL - 1 - frame).min(960) as f32 / 960.;
                let sample = x * scale;
                if sample.abs() > 0.000001 {
                    self.last = self.last.max(frame + 1);
                }
                part.output.write_all(&sample.to_le_bytes())?;
            }
        }
        self.frames += len / 2;
        Ok(())
    }
    pub fn silent(&self) -> usize {
        self.frames.saturating_sub(self.last)
    }
    pub fn finish(self) -> io::Result<()> {
        for part in self.parts {
            let mut out = part.output;
            out.seek(SeekFrom::Start(0))?;
            out.write_all(&header(self.last))?;
            out.flush()?;
            out.get_ref().set_len((HEADER + self.last * 8) as u64)?;
            out.get_ref().sync_all()?;
        }
        Ok(())
    }
}
