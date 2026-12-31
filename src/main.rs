#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod bridge_check;
#[cfg(windows)]
mod catalog;
mod effect;
mod engine;
mod files;
mod graph;
mod mastering;
mod media;
mod midi;
mod mixer;
mod model;
#[cfg(windows)]
mod rack;
mod stems;
mod wav;
fn bridge_test() -> Result<String, String> {
    let exe = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("fluent-bridge.exe");
    bridge_check::check(&exe)
}
#[cfg(windows)]
mod audio;
#[cfg(windows)]
mod desktop;
#[cfg(windows)]
mod studio;

#[cfg(windows)]
fn main() {
    let check = std::env::args_os().any(|a| a == "--check");
    let result = desktop::run(check);
    if check {
        let text = match &result {
            Ok(report) => report.clone(),
            Err(e) => format!("Erreur : {e:?}"),
        };
        if let Some(path) = std::env::args_os().nth(2) {
            let _ = std::fs::write(path, text);
        }
        if result.is_err() {
            std::process::exit(1);
        }
    } else if let Err(e) = result {
        desktop::alert(&format!("Impossible de démarrer le studio.\n{e:?}\nVérifie que Microsoft Edge WebView2 Runtime est installé."));
    }
}
#[cfg(not(windows))]
fn main() {
    eprintln!("L'interface de Fluent Music nécessite Windows 11.")
}

#[cfg(test)]
mod tests {
    #[test]
    fn porcelaine_has_four_playable_timbres() {
        let bank = crate::files::internal_bank().unwrap();
        assert_eq!(bank.get_presets().len(), 4);
        let mut previous = Vec::new();
        let p=crate::files::parse(br#"{"version":1,"project":{"bars":1,"bpm":120,"master":0.8,"tracks":[{"name":"test","volume":0.8,"pan":0,"mute":false,"solo":false,"instrument":"sf2","notes":[]}]}}"#).unwrap();
        let mut engine = crate::engine::Engine::new(48000);
        engine.set_project(std::sync::Arc::new(p.project));
        for program in 0..4 {
            let prepared = crate::engine::PreparedSoundFont::new(&bank, 48000, 0, program).unwrap();
            engine.set_soundfont(Some(prepared));
            let mut out = vec![0.0; 48000];
            engine.note_on(0, 60, 98);
            engine.render(&mut out);
            assert!(out.iter().all(|v| v.is_finite() && v.abs() <= 1.));
            assert!(
                out.iter().any(|v| v.abs() > 0.001),
                "programme muet {program}"
            );
            assert!(previous != out);
            previous = out;
            engine.note_off(0, 60);
        }
    }

    #[test]
    #[ignore = "Générer target/fixture.sf2 avec tools/sf2_fixture.py"]
    fn sf2_signal() {
        let font = crate::files::bank(std::path::Path::new("target/fixture.sf2")).unwrap();
        let prepared = crate::engine::PreparedSoundFont::new(&font, 48000, 0, 0).unwrap();
        let p=crate::files::parse(br#"{"version":1,"project":{"bars":1,"bpm":120,"master":0.8,"tracks":[{"name":"test","volume":0.8,"pan":0,"mute":false,"solo":false,"instrument":"sf2","notes":[{"step":0,"pitch":69,"length":4,"velocity":110}]}]}}"#).unwrap();
        let mut wav = std::io::Cursor::new(Vec::new());
        crate::wav::render(&mut wav, std::sync::Arc::new(p.project), Some(prepared)).unwrap();
        assert!(wav.get_ref()[44..].iter().any(|&v| v != 0));
    }
}
