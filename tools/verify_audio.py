"""Verify the Rust export fixtures using an independent FFmpeg decoder.

Run python tools/verify_audio.py from a checkout. The default executable is a
test-only Windows x64 build in target/. Supply --ffmpeg with another executable
or use --fetch to obtain the pinned PyPI wheel locally, without installing it.
"""

import argparse
from array import array
import hashlib
import math
from pathlib import Path
import re
import subprocess
import sys
import urllib.request
import zipfile


ROOT = Path(__file__).resolve().parents[1]
TARGET = ROOT / "target"
FFMPEG = TARGET / "ffmpeg-check.exe"
WHEEL = TARGET / "imageio_ffmpeg-0.6.0-py3-none-win_amd64.whl"
URL = ("https://files.pythonhosted.org/packages/2c/c6/"
       "fa760e12a2483469e2bf5058c5faff664acf66cadb4df2ad6205b016a73d/" + WHEEL.name)
WHEEL_SHA = "02fa47c83703c37df6bfe4896aab339013f62bf02c5ebf2dce6da56af04ffc0a"
EXE_SHA = "2ce797a0f88d7f067180338fb227f7b1928ea727bd9a4d7a1d022f7c52af71a3"
RATE = 48_000
FRAMES = 2 * RATE
CODECS = {"wav": "pcm_", "aiff": "pcm_", "flac": "flac", "ogg": "vorbis", "mp3": "mp3"}


def verify_hash(data, wanted):
    if hashlib.sha256(data).hexdigest() != wanted:
        raise ValueError("Empreinte SHA256 de FFmpeg incorrecte.")


def fetch():
    TARGET.mkdir(exist_ok=True)
    if not WHEEL.exists():
        with urllib.request.urlopen(URL, timeout=60) as response:
            data = response.read(33_000_000)
        verify_hash(data, WHEEL_SHA)
        WHEEL.write_bytes(data)
    verify_hash(WHEEL.read_bytes(), WHEEL_SHA)
    with zipfile.ZipFile(WHEEL) as archive:
        binary = archive.read("imageio_ffmpeg/binaries/ffmpeg-win-x86_64-v7.1.exe")
    verify_hash(binary, EXE_SHA)
    FFMPEG.write_bytes(binary)


def decode(executable, path, fmt, expected=FRAMES):
    if not path.is_file():
        raise ValueError(f"Fichier absent {path}")
    # Keep the native input sample rate and channel count. Resampling or
    # upmixing here could conceal a broken export header.
    result = subprocess.run(
        [str(executable), "-nostdin", "-hide_banner", "-nostats", "-xerror",
         "-i", str(path), "-map", "0:a:0", "-c:a", "pcm_f32le", "-f", "f32le", "pipe:1"],
        capture_output=True, timeout=20,
    )
    log = result.stderr.decode("utf-8", errors="replace")
    if result.returncode:
        raise ValueError(log.strip()[-600:] or f"Erreur FFmpeg {result.returncode}")
    info = log.partition("Stream mapping:")[0]
    stream = re.search(r"Audio:\s+([^,\s]+)[^,]*,\s*(\d+) Hz,\s*([^,\n]+)", info)
    if not stream or f"Input #0, {fmt}," not in info:
        raise ValueError(f"Conteneur ou en-tête inattendu. {info[-500:]}")
    codec, rate, channels = stream.groups()
    if not codec.startswith(CODECS[fmt]) or int(rate) != RATE or channels.strip() not in ("stereo", "2 channels"):
        raise ValueError(f"Flux inattendu {stream.group(0)}")
    if len(result.stdout) % 8:
        raise ValueError("Trame stéréo tronquée.")
    samples = array("f")
    samples.frombytes(result.stdout)
    if sys.byteorder != "little":
        samples.byteswap()
    frames = len(samples) // 2
    # Lossless outputs must match sample for sample in length. Lossy encoders
    # can leave priming/padding, up to two MPEG Layer III frames.
    tolerance = {"mp3": 2304, "ogg": 1024}.get(fmt, 0)
    if abs(frames - expected) > tolerance:
        raise ValueError(f"Durée anormale, {frames} trames au lieu de {expected}.")
    if not all(math.isfinite(x) and abs(x) < 0.5 for x in samples):
        raise ValueError("Signal non fini ou pic anormal.")
    if not tolerance:
        # Unlike the spectral test below, catch a one-sample shift, any polarity
        # change, or a truncated attack / release in PCM and lossless exports.
        for ch, hz in enumerate((440, 1100)):
            omega = math.tau * hz / RATE
            for i, x in enumerate(samples[ch::2]):
                reference = 0.25 * math.sin(omega*i) if i < FRAMES else 0.0
                # Second pass sends half the level to a single 880 ms tap,
                # with a 55% wet return and no feedback.
                if expected > FRAMES and i >= 42240:
                    reference += 0.25 * 0.5 * 0.55 * math.sin(omega*(i-42240))
                if abs(x - reference) >= 0.00006:
                    raise ValueError(f"Canal {'GD'[ch]} incorrect à la trame {i}.")
    return samples


def tone(samples, channel, hz, lossy):
    # Fit the expected sinusoid with arbitrary phase over 1.8 s, an integral
    # number of cycles at both frequencies. Ignore codec transients at the ends.
    start = RATE // 10
    count = FRAMES - 2*start
    omega = math.tau * hz / RATE
    cosine = sine = power = 0.0
    for i, x in enumerate(samples[2*start + channel:2*(start + count):2]):
        cosine += x * math.cos(omega*i)
        sine += x * math.sin(omega*i)
        power += x * x
    peak = 2.0 * math.hypot(cosine, sine) / count
    fundamental = peak * peak * 0.5
    residual = max(power / count - fundamental, 1e-16)
    snr = 10 * math.log10(max(fundamental, 1e-16) / residual)
    if abs(peak - 0.25) > (0.04 if lossy else 0.001) or snr < (20 if lossy else 55):
        raise ValueError(f"Canal {'GD'[channel]} à {hz} Hz, amplitude {peak:.5f}, S/B {snr:.1f} dB.")
    return f"{hz} Hz {peak:.5f} ({snr:.1f} dB)"


def verify(executable, directory):
    failed = False
    for fmt in CODECS:
        path = directory / f"test.{fmt}"
        try:
            samples = decode(executable, path, fmt)
            lossy = fmt in ("mp3", "ogg")
            left = tone(samples, 0, 440, lossy)
            right = tone(samples, 1, 1100, lossy)
            echo = decode(executable, directory / f"echo.{fmt}", fmt, FRAMES + 42240)
            for channel in [0, 1]:
                attack = max(map(abs, echo[channel:9600:2]))
                tail = max(map(abs, echo[265000+channel:272000:2]))
                if not 0.18 < attack < 0.35 or not 0.045 < tail < 0.10:
                    raise ValueError(f"Attaque {attack:.5f} ou fin de délai {tail:.5f} incorrecte.")
            print(f"OK    {path.name:10s} {len(samples)//2:5d} trames  G {left}  D {right}  écho {len(echo)//2} trames")
        except (ValueError, OSError, subprocess.SubprocessError) as error:
            failed = True
            print(f"ÉCHEC {path.name}  {error}", file=sys.stderr)
    return int(failed)


def main():
    parser = argparse.ArgumentParser(description="Relire les cinq exports 48 kHz stéréo de Fluent Music.")
    parser.add_argument("directory", nargs="?", type=Path, default=TARGET / "roundtrip")
    source = parser.add_mutually_exclusive_group()
    source.add_argument("--ffmpeg", type=Path, help="Chemin de l’exécutable FFmpeg à employer")
    source.add_argument("--fetch", action="store_true", help="Préparer FFmpeg Windows x64 dans target/")
    args = parser.parse_args()
    try:
        if args.fetch:
            fetch()
        if not args.ffmpeg:
            if not FFMPEG.is_file():
                parser.error("FFmpeg absent. Utiliser --fetch ou --ffmpeg.")
            verify_hash(FFMPEG.read_bytes(), EXE_SHA)
    except (OSError, ValueError, zipfile.BadZipFile) as error:
        parser.error(str(error))
    return verify(args.ffmpeg or FFMPEG, args.directory)


if __name__ == "__main__":
    sys.exit(main())
