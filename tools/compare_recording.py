#!/usr/bin/env python3
"""Compare piano-viz's rendering of a MIDI performance against a real
recording of that same performance (e.g. a MAESTRO MIDI/WAV pair).

Because both come from one performance, every difference measured here is
down to piano-viz: its MIDI timing, its synth's pitch, dynamics, and timbre.

usage: compare_recording.py MIDI REAL.wav OURS.wav [--pv target/release/pv]
                            [--json out.json] [--plot out.png] [--name NAME]
Needs numpy and scipy; matplotlib for --plot.
"""
import argparse, csv, io, json, subprocess, sys
import numpy as np
from scipy.io import wavfile
from scipy.signal import find_peaks, resample_poly
from scipy.ndimage import median_filter

SR, NFFT, HOP = 22050, 2048, 256
FPS = SR / HOP  # analysis frames per second (~86)


def load(path):
    sr, x = wavfile.read(path)
    x = x.astype(np.float32)
    if np.issubdtype(wavfile.read(path, mmap=True)[1].dtype, np.integer):
        x /= np.iinfo(wavfile.read(path, mmap=True)[1].dtype).max
    if x.ndim == 2:
        x = x.mean(axis=1)
    g = np.gcd(sr, SR)
    return resample_poly(x, SR // g, sr // g).astype(np.float32)


def stft_mag(x):
    n = 1 + (len(x) - NFFT) // HOP
    frames = np.lib.stride_tricks.as_strided(x, (n, NFFT), (x.strides[0] * HOP, x.strides[0]))
    return np.abs(np.fft.rfft(frames * np.hanning(NFFT).astype(np.float32), axis=1)).astype(np.float32)


def onset_envelope(M):
    """Spectral flux of log magnitude, minus a moving median: attacks only."""
    L = np.log1p(1000 * M)
    flux = np.concatenate([[0], np.maximum(0, np.diff(L, axis=0)).sum(axis=1)])
    env = np.maximum(0, flux - median_filter(flux, size=int(0.5 * FPS)))
    return env / (env.max() + 1e-9)


def lag_frames(a, b, max_lag):
    """Lag (frames) at which b best matches a: positive means b is late."""
    n = len(a) + len(b)
    f = np.fft.irfft(np.fft.rfft(a - a.mean(), n) * np.conj(np.fft.rfft(b - b.mean(), n)), n)
    lags = np.concatenate([np.arange(0, max_lag + 1), np.arange(-max_lag, 0)])
    vals = np.concatenate([f[: max_lag + 1], f[-max_lag:]])
    i = int(np.argmax(vals))
    # Parabolic refinement to sub-frame precision.
    k = i if i <= max_lag else i - len(vals)
    y0, y1, y2 = f[(k - 1) % n], f[k % n], f[(k + 1) % n]
    d = 0.5 * (y0 - y2) / (y0 - 2 * y1 + y2 + 1e-12)
    return -(lags[i] + d)


def drift(a, b, base, win=30.0, step=15.0):
    out = []
    w, st = int(win * FPS), int(step * FPS)
    for s0 in range(0, min(len(a), len(b)) - w, st):
        seg_a = a[s0 : s0 + w]
        s1 = s0 + int(round(base))
        if s1 < 0 or s1 + w > len(b):
            continue
        seg_b = b[s1 : s1 + w]
        if seg_a.sum() < 1 or seg_b.sum() < 1:
            continue
        out.append(((s0 + w / 2) / FPS, (base + lag_frames(seg_a, seg_b, int(0.15 * FPS))) / FPS))
    return np.array(out)


def chroma(M):
    freqs = np.fft.rfftfreq(NFFT, 1 / SR)
    sel = (freqs > 50) & (freqs < 4200)
    pc = np.round(12 * np.log2(freqs[sel] / 440.0) + 69).astype(int) % 12
    C = np.zeros((M.shape[0], 12), np.float32)
    for k in range(12):
        C[:, k] = M[:, sel][:, pc == k].sum(axis=1)
    return C


def pooled(X, seconds):
    k = max(1, int(seconds * FPS))
    n = X.shape[0] // k
    return X[: n * k].reshape(n, k, *X.shape[1:]).mean(axis=1)


def cos_rows(A, B):
    return (A * B).sum(1) / (np.linalg.norm(A, axis=1) * np.linalg.norm(B, axis=1) + 1e-9)


def ltas_bands(M):
    """Long-term average spectrum in third-octave bands, dB."""
    freqs = np.fft.rfftfreq(NFFT, 1 / SR)
    centers = 1000 * 2 ** (np.arange(-14, 11) / 3)  # ~40 Hz .. ~10 kHz
    power = (M ** 2).mean(axis=0)
    out = []
    for c in centers:
        sel = (freqs >= c * 2 ** (-1 / 6)) & (freqs < c * 2 ** (1 / 6))
        out.append(10 * np.log10(power[sel].mean() + 1e-12) if sel.any() else np.nan)
    return centers, np.array(out)


def note_rows(pv, midi):
    csv_text = subprocess.run([pv, "inspect", "--notes", midi], capture_output=True, text=True, check=True).stdout
    return [(float(r["start"]), int(r["pitch"]), int(r["velocity"])) for r in csv.DictReader(io.StringIO(csv_text))]


def note_onset_errors(rows, M, offset, min_vel=40):
    """Per-note timing: where each note's own harmonics rise most steeply,
    within +-100 ms of where the MIDI says it starts. Robust in polyphony,
    and a note whose harmonics never rise (wrong pitch) shows a large error."""
    L = np.log1p(1000 * M)
    rise = np.maximum(0, np.diff(L, axis=0, prepend=L[:1]))
    bin_hz = SR / NFFT
    w = int(0.1 * FPS)
    errs = []
    for start, pitch, vel in rows:
        if vel < min_vel:
            continue
        f0 = 440 * 2 ** ((pitch - 69) / 12)
        bins = [int(round(h * f0 / bin_hz)) for h in (1, 2, 3) if h * f0 < 5000 and h * f0 > 60]
        if not bins:
            continue
        # Frame i is centred on i*HOP + NFFT/2 samples, not on i*HOP.
        c = int(round((start + offset) * FPS - NFFT / (2 * HOP)))
        if c - w < 1 or c + w >= len(rise):
            continue
        cols = rise[c - w : c + w + 1][:, bins].sum(axis=1)
        errs.append((np.argmax(cols) - w) / FPS)
    return np.abs(np.array(errs))


def midi_onsets(pv, midi):
    csv_text = subprocess.run([pv, "inspect", "--notes", midi], capture_output=True, text=True, check=True).stdout
    rows = list(csv.DictReader(io.StringIO(csv_text)))
    starts = np.array(sorted(float(r["start"]) for r in rows))
    vel = {float(r["start"]): int(r["velocity"]) for r in rows}
    # Merge chord notes struck within 25 ms into one onset.
    groups, cur = [], [starts[0]]
    for s in starts[1:]:
        if s - cur[0] < 0.025:
            cur.append(s)
        else:
            groups.append(cur)
            cur = [s]
    groups.append(cur)
    onsets = np.array([g[0] for g in groups])
    loud = np.array([max(vel.get(x, 0) for x in g) for g in groups])
    return onsets, loud, len(rows)


def onset_errors(onsets, env, offset):
    peaks, _ = find_peaks(env, height=0.02, distance=2)
    pt = peaks / FPS
    idx = np.clip(np.searchsorted(pt, onsets + offset), 1, len(pt) - 1)
    near = np.minimum(np.abs(pt[idx] - (onsets + offset)), np.abs(pt[idx - 1] - (onsets + offset)))
    return near


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("midi")
    ap.add_argument("real")
    ap.add_argument("ours")
    ap.add_argument("--pv", default="target/release/pv")
    ap.add_argument("--json")
    ap.add_argument("--plot")
    ap.add_argument("--name", default="")
    a = ap.parse_args()

    real, ours = load(a.real), load(a.ours)
    Mr, Mo = stft_mag(real), stft_mag(ours)
    n = min(len(Mr), len(Mo))
    Mr, Mo = Mr[:n], Mo[:n]
    er, eo = onset_envelope(Mr), onset_envelope(Mo)

    base = lag_frames(er, eo, int(2 * FPS))
    dr = drift(er, eo, base)
    slope = np.polyfit(dr[:, 0] / 60, dr[:, 1] * 1000, 1)[0] if len(dr) > 2 else float("nan")

    rows = note_rows(a.pv, a.midi)
    n_notes = len(rows)
    err_real = note_onset_errors(rows, Mr, 0.0)
    err_ours = note_onset_errors(rows, Mo, base / FPS)

    Cr, Co = pooled(chroma(Mr), 0.5), pooled(chroma(Mo), 0.5)
    active = (Cr.sum(1) > np.percentile(Cr.sum(1), 20)) & (Co.sum(1) > np.percentile(Co.sum(1), 20))
    sim = cos_rows(Cr[active], Co[active])
    shift = int(7 / 0.5)
    chance = cos_rows(Cr[active][shift:], Cr[active][:-shift])

    def db_env(x):
        w = int(0.2 * SR)
        k = len(x) // w
        return 10 * np.log10((x[: k * w].reshape(k, w) ** 2).mean(1) + 1e-10)

    dbr, dbo = db_env(real), db_env(ours)
    k = min(len(dbr), len(dbo))
    dbr, dbo = dbr[:k], dbo[:k]
    loud_mask = dbr > np.percentile(dbr, 10)
    dyn_corr = float(np.corrcoef(dbr[loud_mask], dbo[loud_mask])[0, 1])
    rng = lambda d: float(np.percentile(d[loud_mask], 95) - np.percentile(d[loud_mask], 10))

    centers, lr = ltas_bands(Mr)
    _, lo = ltas_bands(Mo)
    tilt = (lo - lr) - np.nanmean(lo - lr)  # tonal balance difference, level removed

    res = {
        "name": a.name,
        "notes": n_notes,
        "duration_s": round(n / FPS, 1),
        "offset_ms": round(base / FPS * 1000, 1),
        "drift_ms_per_min": round(float(slope), 3),
        "drift_spread_ms": round(float(np.ptp(dr[:, 1]) * 1000), 1) if len(dr) else None,
        "note_onset_median_err_ms_real": round(float(np.median(err_real)) * 1000, 1),
        "note_onsets_within_25ms_real": round(float((err_real <= 0.025).mean()), 3),
        "note_onset_median_err_ms_ours": round(float(np.median(err_ours)) * 1000, 1),
        "note_onsets_within_25ms_ours": round(float((err_ours <= 0.025).mean()), 3),
        "chroma_similarity": round(float(sim.mean()), 3),
        "chroma_chance": round(float(chance.mean()), 3),
        "loudness_correlation": round(dyn_corr, 3),
        "dynamic_range_db_real": round(rng(dbr), 1),
        "dynamic_range_db_ours": round(rng(dbo), 1),
        "level_diff_db": round(float(np.median(dbo[loud_mask] - dbr[loud_mask])), 1),
        # How far below the real room our quietest moments (rests, fades) sit, level removed.
        "quiet_gap_db": round(float(np.median(dbo[~loud_mask] - dbr[~loud_mask]) - np.median(dbo[loud_mask] - dbr[loud_mask])), 1),
        "tonal_balance_db": {f"{c:.0f}": round(float(t), 1) for c, t in zip(centers, tilt) if np.isfinite(t)},
    }
    out = json.dumps(res, indent=1)
    print(out)
    if a.json:
        open(a.json, "w").write(out)
    if a.plot:
        import matplotlib
        matplotlib.use("Agg")
        import matplotlib.pyplot as plt
        fig, ax = plt.subplots(2, 2, figsize=(12, 7))
        fig.suptitle(f"piano-viz vs. real recording — {a.name}")
        ax[0, 0].plot(dr[:, 0], (dr[:, 1] - base / FPS) * 1000, "o-")
        ax[0, 0].set(title="Timing drift (relative to start)", xlabel="seconds", ylabel="ms")
        t = np.arange(k) * 0.2
        ax[0, 1].plot(t, dbr, lw=0.6, label="real")
        ax[0, 1].plot(t, dbo - res["level_diff_db"], lw=0.6, label="piano-viz (level-matched)")
        ax[0, 1].set(title=f"Loudness (r = {dyn_corr:.2f})", xlabel="seconds", ylabel="dB")
        ax[0, 1].legend()
        ax[1, 0].plot(np.arange(len(sim)) * 0.5, sim, lw=0.5)
        ax[1, 0].axhline(chance.mean(), color="gray", ls="--", label="chance")
        ax[1, 0].set(title=f"Pitch-content similarity (mean {sim.mean():.2f})", xlabel="active seconds", ylim=(0, 1))
        ax[1, 0].legend()
        ax[1, 1].semilogx(centers, tilt, "o-")
        ax[1, 1].axhline(0, color="gray", lw=0.5)
        ax[1, 1].set(title="Tonal balance: piano-viz minus real", xlabel="Hz", ylabel="dB")
        fig.tight_layout()
        fig.savefig(a.plot, dpi=90)


if __name__ == "__main__":
    main()
