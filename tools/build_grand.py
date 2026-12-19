#!/usr/bin/env python3
"""Build assets/grand.pvgrand, the built-in concert grand, from the
Salamander Grand Piano V3 (Yamaha C5, Alexander Holm, CC-BY 3.0).

usage: python3 -I tools/build_grand.py SALAMANDER_44K16_DIR OUT.pvgrand

Each sampled note keeps its attack and early decay, where the timbre lives,
then a short loop of its tail. The synth's volume envelope continues the
decay from there at the rate measured from that very sample, so the piano
rings out like the real one at a fraction of the memory: about 120 MB of
PCM in the synth instead of 400.

Needs numpy, scipy and ffmpeg (with libvorbis).
"""
import io, os, struct, subprocess, sys, tempfile
import numpy as np
from scipy.io import wavfile
from scipy.signal import correlate

SR = 44100
ROOTS = ["A0", "C1", "D#1", "F#1", "A1", "C2", "D#2", "F#2", "A2", "C3", "D#3", "F#3",
         "A3", "C4", "D#4", "F#4", "A4", "C5", "D#5", "F#5", "A5", "C6", "D#6", "F#6",
         "A6", "C7", "D#7", "F#7", "A7", "C8"]
NAMES = {"C": 0, "C#": 1, "D": 2, "D#": 3, "E": 4, "F": 5, "F#": 6, "G": 7, "G#": 8, "A": 9, "A#": 10, "B": 11}
# Six of the sixteen velocity layers, with the velocity span each now covers
# (the layers between are folded into their neighbours).
LAYERS = [(2, 1, 34), (5, 35, 46), (8, 47, 64), (11, 65, 88), (14, 89, 112), (16, 113, 127)]
QUALITY = "5"  # libvorbis -q: ~160 kb/s stereo, transparent for piano


def midi(name):
    pc = name[:-1]
    return 12 * (int(name[-1]) + 1) + NAMES[pc]


def head_seconds(key):
    """Attack and early decay kept verbatim: long in the bass, short on top."""
    return 6.0 * (1.5 / 6.0) ** ((key - 21) / 87)


def loop_seconds(key):
    return 0.5 * 0.5 ** ((key - 21) / 87)


def env_db(x, w):
    k = len(x) // w
    p = (x[: k * w] ** 2).reshape(k, w).mean(1)
    return 10 * np.log10(p + 1e-12)


def process(path, key):
    sr, x = wavfile.read(path)
    assert sr == SR and x.ndim == 2, path
    x = x.astype(np.float64) / 32768.0
    mono = x.mean(1)
    peak = np.abs(mono).max()
    # Start just before the hammer: a millisecond ahead of -40 dB.
    first = int(np.argmax(np.abs(mono) > peak * 0.01))
    x = x[max(0, first - SR // 1000):]
    mono = x.mean(1)

    w = SR // 20
    env = env_db(mono, w)
    head = min(head_seconds(key), len(mono) / SR - 1.0)
    # The string's decay rate over the stretch the loop will stand in for:
    # from the end of the head for up to 4 s, stopping 10 dB above the
    # recording's noise floor so the hiss doesn't flatten the fit. Where the
    # floor comes sooner (the top octaves), the last 0.75 s before it.
    floor = float(np.percentile(env[-20:], 50))
    ip = int(np.argmax(env))
    near = np.where((env < floor + 10) & (np.arange(len(env)) > ip))[0]
    stop = near[0] if len(near) else len(env)
    i0 = int(head * 20)
    i1 = min(i0 + 80, stop)
    if i1 - i0 < 10:
        i1 = stop
        i0 = max(ip + 4, i1 - 15)
    if i1 - i0 < 4:  # a sample already near its floor: its first moments
        i0, i1 = ip + 1, min(len(env), ip + 16)
    t = np.arange(i0, i1) * 0.05
    slope = float(np.polyfit(t, env[i0:i1], 1)[0])  # dB per second, negative
    slope = float(np.clip(slope, -80.0, -1.0))

    # Loop [a, e): length chosen near the target to best match the seam.
    e = int(head * SR)
    L0 = int(loop_seconds(key) * SR)
    C = int(0.4 * L0)
    tail = mono[e - C:e]
    lo, hi = e - int(1.1 * L0), e - int(0.9 * L0)
    window = mono[lo - C:hi]
    num = correlate(window, tail, mode="valid", method="fft")
    energy = np.sqrt(np.convolve(window ** 2, np.ones(C), mode="valid")) + 1e-9
    a = lo + int(np.argmax(num / energy))

    # Flatten the decay from a - C on: the synth's envelope decays it from
    # there instead, so every pass round the loop sits at the same level.
    start = a - C
    n = e - start
    g = 10 ** (-slope * (np.arange(n) / SR) / 20)
    y = x[:e].copy()
    y[start:e] *= g[:, None]
    # Crossfade the loop's end into what precedes its start (equal power).
    ramp = np.linspace(0, 1, C)
    fade_in, fade_out = np.sin(ramp * np.pi / 2), np.cos(ramp * np.pi / 2)
    src = y[a - C:a].copy()
    y[e - C:e] = y[e - C:e] * fade_out[:, None] + src * fade_in[:, None]
    # Guard samples past the loop end, for the interpolator.
    y = np.concatenate([y, y[a:a + 16]])
    return y, a, e, start / SR, slope


def vorbis(y):
    with tempfile.TemporaryDirectory() as d:
        wav, ogg = os.path.join(d, "s.wav"), os.path.join(d, "s.ogg")
        wavfile.write(wav, SR, (np.clip(y, -1, 1) * 32767).astype(np.int16))
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", wav, "-c:a", "libvorbis",
                        "-q:a", QUALITY, ogg], check=True)
        return open(ogg, "rb").read()


# Corrections in cents from Markus Fiedler's retuned Salamander SFZ, used up
# to A3: a short window can't resolve a weak low fundamental to a few cents.
# (His file leaves C3 out; it takes its neighbours' mean.)
RETUNE_BASS = {"A0": 10, "C1": 13, "D#1": 11, "F#1": -3, "A1": -9, "C2": -9, "D#2": -11, "F#2": -7,
               "A2": -4, "C3": -5, "D#3": -6, "F#3": -3, "A3": -3}


def stretch_cents(key):
    """Where a concert tuner puts each note: equal temperament through the
    middle, the top octaves gently sharp (+25 cents at C8), so the treble
    agrees with the inharmonic partials of the strings below it."""
    return 25.0 * ((key - 72) / 36) ** 1.6 if key > 72 else 0.0


def measured_cents(path, key):
    """The recorded note's pitch against equal temperament, from its
    fundamental just after the attack."""
    sr, x = wavfile.read(path)
    m = x[:, 0].astype(np.float64)
    on = int(np.argmax(np.abs(m) > np.abs(m).max() * 0.05))
    seg = m[on + int(0.01 * sr):on + int(0.6 * sr)]
    seg = seg * np.hanning(len(seg))
    spec = np.abs(np.fft.rfft(seg, 1 << 18))
    fr = np.fft.rfftfreq(1 << 18, 1 / sr)
    f0 = 440 * 2 ** ((key - 69) / 12)
    band = (fr > f0 * 0.9) & (fr < f0 * 1.1)
    return float(1200 * np.log2(fr[band][np.argmax(spec[band])] / f0))


def tuning(src, root):
    key = midi(root)
    if root in RETUNE_BASS:
        return float(RETUNE_BASS[root])
    return stretch_cents(key) - measured_cents(os.path.join(src, f"{root}v16.wav"), key)


def main(src, out):
    entries = []
    for root in ROOTS:
        key = midi(root)
        lokey = 21 if key == 21 else key - 1
        hikey = 108 if key == 108 else key + 1
        # A string decays at its own rate however hard it is struck; the
        # loudest layer measures it best, clear of the noise floor.
        loud_slope = process(os.path.join(src, f"{root}v16.wav"), key)[4]
        tune = tuning(src, root)
        for layer, lovel, hivel in LAYERS:
            y, a, e, hold, _ = process(os.path.join(src, f"{root}v{layer}.wav"), key)
            slope = loud_slope
            data = vorbis(y)
            entries.append((key, lokey, hikey, lovel, hivel, len(y), a, e, hold, slope, tune, data))
            print(f"{root:>3} v{layer:<2} head {e / SR:4.1f}s loop {(e - a) / SR:4.2f}s "
                  f"decay {slope:6.1f} dB/s tune {tune:+5.1f}c {len(data) // 1024:4d} KiB", flush=True)
    note = ("Salamander Grand Piano V3, Yamaha C5, by Alexander Holm. "
            "CC-BY 3.0, https://creativecommons.org/licenses/by/3.0/").encode()
    with open(out, "wb") as f:
        f.write(b"PVGRAND2")
        f.write(struct.pack("<IHH", SR, len(entries), len(note)))
        f.write(note)
        for key, lokey, hikey, lovel, hivel, frames, a, e, hold, slope, tune, data in entries:
            f.write(struct.pack("<BBBBBIIIfffI", key, lokey, hikey, lovel, hivel, frames, a, e,
                                hold, slope, tune, len(data)))
            f.write(data)
    print(f"wrote {out}: {os.path.getsize(out) / 1e6:.1f} MB, "
          f"{sum(x[5] for x in entries) / SR:.0f} s of audio")


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
