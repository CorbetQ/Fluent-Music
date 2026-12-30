//! Discovery reads the PE machine field only. Opening a project, scanning and
//! refreshing the catalogue never load a module or authorize a path from JSON.
use serde_json::{json, Value};
use std::{
    env,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
};

#[derive(serde::Serialize, Debug)]
struct Item {
    name: String,
    format: String,
    path: PathBuf,
}
fn roots() -> Vec<PathBuf> {
    let mut roots = vec![];
    for root in [
        env::var_os("CommonProgramFiles").map(PathBuf::from),
        env::var_os("CommonProgramW6432").map(PathBuf::from),
        env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Programs/Common")),
        env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(PathBuf::from)),
    ]
    .into_iter()
    .flatten()
    {
        for fmt in ["VST3", "CLAP"] {
            roots.push(root.join(fmt));
        }
    }
    if let Some(paths) = env::var_os("CLAP_PATH") {
        roots.extend(env::split_paths(&paths));
    }
    roots.sort();
    roots.dedup();
    roots
}
fn amd64(path: &Path) -> std::io::Result<bool> {
    let mut f = File::open(path)?;
    let mut dos = [0; 64];
    f.read_exact(&mut dos)?;
    if &dos[..2] != b"MZ" {
        return Ok(false);
    }
    let ptr = u32::from_le_bytes(dos[60..].try_into().unwrap());
    f.seek(SeekFrom::Start(ptr.into()))?;
    let mut head = [0; 26];
    f.read_exact(&mut head)?;
    Ok(&head[..6] == b"PE\0\0\x64\x86" && head[23] & 0x20 != 0 && head[24..] == [11, 2])
}
fn scan(roots: Vec<PathBuf>) -> Vec<Item> {
    use std::os::windows::fs::MetadataExt;
    let mut pending: Vec<_> = roots
        .into_iter()
        .filter(|p| p.is_absolute() && !p.to_string_lossy().starts_with(['\\', '/']))
        .map(|p| (p, 0))
        .collect();
    let mut found = vec![];
    let mut visited = std::collections::HashSet::new();
    let mut budget = 50000usize;
    while let Some((path, depth)) = pending.pop() {
        if budget == 0 || found.len() >= 4096 {
            break;
        }
        budget -= 1;
        if depth > 16 || !visited.insert(path.to_string_lossy().to_lowercase()) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || meta.is_dir() && meta.file_attributes() & 0x400 != 0 {
            continue;
        }
        let format = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_uppercase();
        if meta.is_dir() {
            if format == "VST3" {
                pending.push((path.join("Contents/x86_64-win"), depth + 1));
                continue;
            }
            if let Ok(dir) = fs::read_dir(path) {
                for file in dir.flatten().take(budget.saturating_sub(pending.len())) {
                    pending.push((file.path(), depth + 1));
                }
            }
        } else if meta.is_file()
            && matches!(format.as_str(), "CLAP" | "VST3")
            && amd64(&path).unwrap_or(false)
        {
            let name = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            found.push(Item { name, format, path });
        }
    }
    found.sort_by_cached_key(|i| (i.name.to_lowercase(), i.format.clone(), i.path.clone()));
    found
}

#[derive(Default)]
pub struct Catalog {
    items: Vec<Item>,
    pending: Option<Receiver<Vec<Item>>>,
    announce: bool,
}
impl Catalog {
    pub fn start(&mut self) {
        if self.pending.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.announce = true;
        std::thread::spawn(move || {
            let _ = tx.send(scan(roots()));
        });
    }
    pub fn pick(&self, index: u64) -> Result<PathBuf, String> {
        if self.pending.is_some() {
            return Err("Indexation en cours.".into());
        }
        self.items
            .get(index as usize)
            .map(|i| i.path.clone())
            .ok_or_else(|| "Module absent du catalogue.".into())
    }
    pub fn poll(&mut self) -> Option<Value> {
        if let Some(pending) = &self.pending {
            match pending.try_recv() {
                Ok(items) => {
                    self.items = items;
                    self.pending = None;
                    self.announce = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.announce = true;
                }
                _ => {}
            }
        }
        if !std::mem::take(&mut self.announce) {
            return None;
        }
        Some(json!({"type":"catalog","items":self.items,"scanning":self.pending.is_some()}))
    }
}
#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "Uses the two local x64 fixtures"]
    fn x64_fixtures_index_bundle_and_file_without_loading() {
        let src = std::env::current_dir().unwrap().join("target");
        let root = src.join("catalog-test");
        let bundle = root.join("Gain.vst3/Contents/x86_64-win");
        std::fs::create_dir_all(&bundle).unwrap();
        std::fs::copy(src.join("test.vst3"), bundle.join("Gain.vst3")).unwrap();
        std::fs::copy(src.join("test.clap"), root.join("Fluent.clap")).unwrap();
        std::fs::write(root.join("bad.clap"), b"MZ").unwrap();
        let items = super::scan(vec![root.clone(), root]);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].name, "Fluent");
        assert_eq!(items[1].name, "Gain");
    }
}
