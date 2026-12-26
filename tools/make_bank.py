"""Rebuild Porcelaine.sf2 using original synthetic single-instrument waveforms."""
from math import cos, exp, gcd, log2, pi, sin, tau
from pathlib import Path
from struct import pack


RATE = 44_000  # Every sample root has an exact number of cycles at this rate.
ROOTS = range(33, 118, 12)
# Name, attack / decay / release in seconds, sustain attenuation in centibels.
PRESETS = [
    (b"Piano Lune", 0.006, 6.4, 0.57, 980),
    (b"Basse Ronde", 0.004, 1.8, 0.23, 55),
    (b"Nappe Aurore", 0.19, 3.2, 2.45, 28),
    (b"Cristal", 0.003, 2.6, 1.32, 980),
]


def chunk(tag, *parts):
    data = b"".join(parts)
    assert len(tag) == 4 and len(data) % 2 == 0
    return pack("<4sI", tag, len(data)) + data


def timecents(seconds):
    return round(1200 * log2(seconds))


def waveform(program, layer, root, high):
    """Return mono PCM with an evolving onset and an exactly periodic tail."""
    frequency = round(440 * 2 ** ((root - 69) / 12))
    period = RATE // gcd(RATE, frequency)
    highest = 440 * 2 ** ((high - 69) / 12)
    # Each tuple describes a partial by frequency ratio, amplitude and phase.
    # The onset adds short-lived inharmonic modes with individual decay rates.
    if program == 0:
        body = [(1, 1, 0), (2, .14, .3), (3, .085, .6), (4, .035, .8)]
        onset = [(2.007, .30, .1, 5), (3.01, .16, 1.4, 10),
                 (6.98, .17, .1, 16), (11.7, .07, 0, 52)]
    elif program == 1:
        body = [(1, 1, 0), (2, .38, 1.3), (3, .19, .3), (4, .10, 2.4),
                (5, .07, .7), (7, .043, 1.1), (9, .022, 1.3)]
        onset = [(3, .2, .4, 28), (5.02, .12, 1, 26), (8.04, .08, .5, 58)]
    elif program == 2:
        # Two asymmetric spectra, slightly detuned and panned in the zone data.
        body = [(k, 1 / k ** (1.22 if layer else 1.1), k*k*.47 + layer*.84)
                for k in range(1, 23) if not layer or k % 2]
        onset = []
    else:
        body = [(1, 1, 0), (3, .024, .9)]
        onset = [(2.758, .58, .3, 3), (5.411, .27, .7, 7),
                 (8.96, .22, .2, 21), (13.22, .12, .4, 46)]
    # Avoid aliasing at the top of each key range, including the last octave.
    body = [h for h in body if h[0] * highest < 14_500]
    onset = [h for h in onset if h[0] * highest < 14_500]
    loop = [sum(a * sin(tau * frequency * k * j / RATE + phi)
                for k, a, phi in body) for j in range(period)]
    start = max(period, int(RATE * [.39, .13, 0, .48][program]) // period * period)
    end = start + max(2, 128 // period + 1) * period
    data = []
    for j in range(end + 16):
        x = loop[j % period]
        if j < start and onset:
            t = j / RATE
            # Cosine taper reaches zero with zero slope before the loop starts.
            weight = .5 + .5 * cos(pi * min(1, j / (start - 16)))
            x += weight * sum(a * exp(-decay * t) * sin(tau * frequency * k * t + phi)
                              for k, a, phi, decay in onset)
        data.append(x)
    peak = [.85, .86, .50 if layer else .64, .89][program]
    scale = peak * 32767 / max(map(abs, data))
    assert data[start-8:start+8] == data[end-8:end+8]
    return pack(f"<{len(data)}h", *(round(v * scale) for v in data)), start, end


def bank():
    info = chunk(b"LIST", b"INFO", chunk(b"ifil", pack("<HH", 2, 1)),
                 chunk(b"isng", b"EMU8000\0"), chunk(b"INAM", b"Porcelaine\0\0"))
    pcm = bytearray()
    phdr, pbag, pgen, inst, ibag, igen, shdr = (bytearray() for _ in range(7))
    for program, (name, attack, decay, release, sustain) in enumerate(PRESETS):
        phdr += pack("<20sHHH12x", name, program, 0, program)
        pbag += pack("<HH", program, 0)
        pgen += pack("<HH", 41, program)
        inst += pack("<20sH", name, len(ibag) // 4)
        for root in ROOTS:
            low = 0 if root == ROOTS[0] else root - 6
            high = 127 if root == ROOTS[-1] else root + 5
            for layer in range(2 if program == 2 else 1):
                samples, begin, end = waveform(program, layer, root, high)
                offset, index = len(pcm) // 2, len(shdr) // 46
                pcm += samples + bytes(46 * 2)
                sample_name = name + f" {root}-{layer}".encode("ascii")
                shdr += pack("<20s5IBbHH", sample_name, offset, offset + len(samples) // 2,
                             offset + begin, offset + end, RATE, root, 0, 0, 1)
                ibag += pack("<HH", len(igen) // 4, 0)
                # keyRange comes first, sampleID last, with the envelope in between.
                igen += pack("<HBB", 43, low, high)
                controls = {34: timecents(attack), 36: timecents(decay), 37: sustain,
                            38: timecents(release), 54: 1}
                if program == 1:
                    controls.update({7: 27, 8: min(12900, 8050 + (root - 33) * 70),
                                     11: 2550, 28: timecents(.16), 29: 1000})
                if program == 2:
                    controls.update({17: 215 if layer else -215, 52: 5 if layer else -3,
                                     5: 3, 21: timecents(.22), 22: -3300})
                for op, value in sorted(controls.items()):
                    igen += pack("<Hh", op, value)
                igen += pack("<HH", 53, index)
    phdr += pack("<20s4xH12x", b"EOP", len(pbag) // 4)
    pbag += pack("<HH", len(pgen) // 4, 0)
    inst += pack("<20sH", b"EOI", len(ibag) // 4)
    ibag += pack("<HH", len(igen) // 4, 0)
    params = chunk(b"LIST", b"pdta", chunk(b"phdr", phdr), chunk(b"pbag", pbag),
                   chunk(b"pmod", bytes(10)), chunk(b"pgen", pgen, bytes(4)),
                   chunk(b"inst", inst), chunk(b"ibag", ibag),
                   chunk(b"imod", bytes(10)), chunk(b"igen", igen, bytes(4)),
                   chunk(b"shdr", shdr, pack("<46s", b"EOS")))
    return chunk(b"RIFF", b"sfbk", info, chunk(b"LIST", b"sdta", chunk(b"smpl", pcm)), params)


if __name__ == "__main__":
    output = Path(__file__).resolve().parents[1] / "assets" / "Porcelaine.sf2"
    data = bank()
    assert len(data) < 1024 * 1024
    output.parent.mkdir(exist_ok=True)
    output.write_bytes(data)
    print(output, len(data))
