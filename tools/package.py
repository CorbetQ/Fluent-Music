"""Package Fluent Music, the x64 bridge, codec DLL, notices and project sources."""
from pathlib import Path
from struct import unpack_from
from zipfile import ZipFile, ZIP_DEFLATED

ROOT = Path(__file__).resolve().parents[1]
DIST = ROOT / "dist"


def package():
    entries = {}
    for name, machine in [
        ("Fluent-Music.exe", 0xAA64),
        ("fluent-bridge.exe", 0x8664),
        ("sndfile.dll", 0x8664),
        ("VST3/Fluent Demo.vst3", 0x8664),
        ("CLAP/Fluent Demo.clap", 0x8664),
    ]:
        path = DIST / name
        raw = path.read_bytes()
        offset = unpack_from("<I", raw, 60)[0]
        if raw[:2] != b"MZ" or raw[offset:offset+4] != b"PE\0\0" or unpack_from("<H", raw, offset+4)[0] != machine:
            raise ValueError(f"Architecture incorrecte pour {name}")
        entries[name] = path

    if (DIST / "CODECS.txt").read_bytes() != (ROOT / "CODECS.txt").read_bytes():
        raise ValueError("Notice des codecs obsolète dans dist. Relancer tools/codecs.ps1.")
    entries["CODECS.txt"] = DIST / "CODECS.txt"
    entries["sources/CODECS.txt"] = ROOT / "CODECS.txt"
    for name in ("README.md", "LICENSE", "THIRD_PARTY_NOTICES.md", "BUILD.md", "INSTALL.md"):
        entries[name] = ROOT / name
        entries["sources/" + name] = ROOT / name
    for name in (".gitignore", ".gitattributes", "Cargo.toml", "Cargo.lock"):
        entries["sources/" + name] = ROOT / name
    for folder in ("tools", "assets", "src", "ui", "packaging"):
        for path in sorted((ROOT / folder).rglob("*")):
            if path.is_file() and path.suffix in {".rs", ".ps1", ".py", ".sf2", ".html", ".js", ".css", ".svg", ".png", ".xml"}:
                entries["sources/" + path.relative_to(ROOT).as_posix()] = path

    dest = DIST / "Fluent-Music-0.4.0-Windows-ARM64.zip"
    with ZipFile(dest, "w", ZIP_DEFLATED, compresslevel=8) as archive:
        for name, path in entries.items():
            archive.write(path, name)
    with ZipFile(dest) as archive:
        if archive.testzip() is not None or len(archive.namelist()) != len(entries):
            raise ValueError("Échec du contrôle de l'archive")
        for name, path in entries.items():
            if archive.read(name) != path.read_bytes():
                raise ValueError(f"Contenu incorrect pour {name}")
    print(f"{dest.name} · {len(entries)} fichiers vérifiés · {dest.stat().st_size} octets")


if __name__ == "__main__":
    package()
