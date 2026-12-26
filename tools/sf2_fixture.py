"""Generate target/fixture.sf2 for RustySynth smoke tests, using only Python."""
from math import sin, tau
from pathlib import Path
from struct import pack


def chunk(tag, *parts):
    data = b"".join(parts)
    assert len(tag) == 4 and len(data) % 2 == 0
    return pack("<4sI", tag, len(data)) + data


def soundfont():
    name = b"Calibration"
    info = chunk(
        b"LIST", b"INFO",
        chunk(b"ifil", pack("<HH", 2, 1)),
        chunk(b"isng", b"EMU8000\0"),
        chunk(b"INAM", name + b"\0"),
    )
    # At 44 kHz, a 440 Hz test signal repeats exactly every 100 samples.
    # Loop the inner three cycles. Keep 46 silent guard samples after the end.
    cycle = pack("<100h", *(round(10000 * sin(tau * i / 100)) for i in range(100)))
    sdta = chunk(b"LIST", b"sdta", chunk(b"smpl", cycle * 5, bytes(46 * 2)))
    # One preset at bank 0, patch 0. Each table includes its terminal record.
    pdta = chunk(
        b"LIST", b"pdta",
        chunk(b"phdr", pack("<20s18x", name), pack("<20s4xH12x", b"EOP", 1)),
        chunk(b"pbag", pack("<4H", 0, 0, 1, 0)),
        chunk(b"pmod", bytes(10)),
        chunk(b"pgen", pack("<HH4x", 41, 0)),  # instrument 0
        chunk(b"inst", pack("<20sH20sH", name, 0, b"EOI", 1)),
        chunk(b"ibag", pack("<4H", 0, 0, 2, 0)),
        chunk(b"imod", bytes(10)),
        chunk(b"igen", pack("<4H4x", 54, 1, 53, 0)),  # loop on, sample 0
        chunk(b"shdr", pack("<20s5IBbHH", name, 0, 500, 100, 400, 44000, 69, 0, 0, 1),
              pack("<46s", b"EOS")),
    )
    return chunk(b"RIFF", b"sfbk", info, sdta, pdta)


if __name__ == "__main__":
    output = Path(__file__).resolve().parents[1] / "target" / "fixture.sf2"
    output.parent.mkdir(exist_ok=True)
    output.write_bytes(soundfont())
    print(output)
