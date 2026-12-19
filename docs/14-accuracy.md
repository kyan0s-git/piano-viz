# Accuracy against real performances

What a visualizer shows and plays has to match what the pianist did. This
page measures that against recordings of real performances, explains each
number, and records how to reproduce it.

## Data

[MAESTRO v3](https://magenta.tensorflow.org/datasets/maestro) pairs
Yamaha Disklavier MIDI with audio of the same performance, aligned to about
3 ms. Five pieces, picked for being hard on a renderer: dense, fast, wide,
and heavily pedaled.

| Piece | Notes | Length |
|---|---:|---:|
| Bach, WTC I Prelude & Fugue in F♯ major | 1,314 | 3:49 |
| Chopin, Ballade No. 1 in G minor | 5,156 | 9:13 |
| Balakirev, *Islamey* | 8,357 | 8:13 |
| Liszt, Transcendental Étude No. 10 | 4,869 | 4:18 |
| Liszt, Mephisto Waltz No. 1 | 9,728 | 11:12 |

MAESTRO is CC BY-NC-SA, so none of it is in this repository. The
comparison tool works on any MIDI file with a recording of it.

## Method

`tools/compare_recording.py MIDI REAL.wav OURS.wav` (Python with numpy,
scipy and optionally matplotlib) renders nothing itself; it compares the
recording with `pv audio`'s output for the same MIDI file:

- **Timing.** Onset-strength envelopes of both files are cross-correlated
  in 30 s windows. The lag of each window gives the offset, its slope the
  drift, its spread the jitter. Then, per note, the rise in energy at the
  note's first three harmonics locates its onset in each recording.
- **Pitch content.** 12-bin chroma per frame, cosine similarity between
  the recordings. *Chance* is the similarity of the real recording with
  itself shifted by 4 s: what two unrelated moments of the same piece score.
- **Dynamics.** Loudness envelopes in 200 ms windows: correlation, and the
  spread between the 10th and 95th percentile.
- **Tonal balance.** Long-term spectrum in third-octave bands, each file's
  overall level removed. The difference per band says where our piano is
  too bright or too dull.

## Results

| Piece | Drift (ms/min) | Onsets within 25 ms | Chroma (chance) | Loudness corr. | Dyn. range real / ours (dB) |
|---|---:|---:|---:|---:|---:|
| Bach | −0.74 | 91% | 0.958 (0.641) | 0.74 | 11.1 / 10.2 |
| Chopin | 0.14 | 72% | 0.953 (0.770) | 0.92 | 21.8 / 26.1 |
| Islamey | 0.33 | 64% | 0.969 (0.812) | 0.90 | 16.9 / 16.0 |
| Liszt Étude | −0.67 | 70% | 0.968 (0.814) | 0.76 | 10.9 / 9.1 |
| Mephisto | −0.01 | 66% | 0.960 (0.774) | 0.91 | 20.6 / 20.7 |

Tonal balance: RMS difference across 25 bands from 39 Hz to 10 kHz is
**1.24 dB**, from 6.22 dB before calibration.

What the numbers say:

- **Timing is exact.** Drift stays under 1 ms per minute, and the window
  lags spread by at most 12 ms over 11 minutes, which is the resolution of
  the measurement. Nothing accumulates: the tempo map and the audio clock
  agree with the performance.
- **Per-note onsets** are measured in the real recording against the MIDI
  times. In slow music (Bach) 91% land within 25 ms; in the virtuoso pieces
  fewer do, because thousands of notes overlap and the measurement can't
  separate them. The median error is one or two analysis frames (11.6 ms
  and 23.2 ms) in every piece.
- **The right notes sound at the right time**: chroma similarity of 0.95 to
  0.97, against 0.64 to 0.81 for unrelated moments.
- **Dynamics follow the performance** (correlation 0.74 to 0.92). The two
  lower scores are the two most uniformly loud pieces, where there is
  little dynamic shape to follow.

### What calibration changed

These measurements were made with the synthesized piano that was the
built-in sound at the time; it is now the fallback when the sampled grand
(see [Audio](06-audio.md)) isn't installed. The grand has not yet been
put through the same spectral comparison.

The generated piano started out 6 dB off in tonal balance: too much low
bass, a hollow midrange, and too bright above 4 kHz. The built-in piano
now runs through three fixed filters (a low shelf at 53 Hz, −7.7 dB; a
peak at 537 Hz, +7.9 dB; a high shelf at 5.1 kHz, −14.4 dB), fitted to the
mean difference over all five pieces. Its velocity response follows the
Disklavier's (exponent 1.3), which brought soft passages down to their real
level. Both apply only to the built-in piano; a user's SoundFont is played
as its author voiced it.

### Known differences

- **Silence is silent.** In rests the recordings sit at about −53 dB of
  hall and microphone noise; ours drops to digital silence. A longer
  release and twice the reverb send changed the quietest frames by under
  half a decibel, so the gap is the room, not the piano. Adding noise to
  match would make every export worse.
- **Room size.** At the time this was the synthesizer's fixed reverb,
  smaller than the halls in MAESTRO. The master chain now has its own
  hall (about 2 s, selectable), which was tuned by ear, not measured
  against these recordings.

## Playing notation like a pianist

`pv-core/src/perform.rs` plays files typed in from the score (one
loudness, every note on the grid) with a pianist's expression. It was
tuned on 6 MAESTRO performances and 24 Mutopia notation files, then
checked on 40 MAESTRO performances it had never seen
(`cargo run --release -p pv-midi --example perform_eval`):

| | Tuning set | Held out |
|---|---|---|
| Notation vs. performance told apart | 30 of 30 | 40 of 40 |
| Dynamics: correlation with the pianist's, from a flattened copy | +0.23 | +0.25 |
| Pedal down when the pianist's was | 75% | 65% |

To measure dynamics, each performance was flattened to one velocity and
put back through the processing; the correlation is between the velocities
it restored and the pianist's. Zero would be no better than flat. The
largest single cue is voicing: pianists in the held-out set played the
melody 3.8 velocity steps above the notes around it and the bass 4.8
below, and the processing does the same. Most of what remains is
interpretation a rule can't know: which phrase is the climax, where to
linger.

Performances (40 of 40) are left as played; only mistakes are cleaned.

## Hands

Hand coloring needs to know which hand played each note. Files with one
track per hand say so. Digital-piano recordings, MAESTRO included, have
both hands on one track. For those piano-viz follows two hands through
the piece: each chord is cut where both hands stay playable (span, finger
count, keys still held) and near where each hand just was, with an 8-way
beam search so a choice is judged by the chords after it too.

Against 35 two-staff files from the [Mutopia Project](https://www.mutopiaproject.org)
(33,884 notes: Bach, Scarlatti, Mozart, Beethoven, Schumann, Chopin,
Brahms, Grieg, Debussy, Satie), with the staves hidden from the inference:

| Method | Notes in the right hand |
|---|---:|
| Fixed split at the best pitch for each piece | 83.6% |
| Inferred | **91.5%** |

Run it with
`cargo run --release -p pv-midi --example hands_eval -- FILES.mid`.

## Reproducing

```sh
cargo build --release
pv audio piece.mid -o ours.wav
python3 tools/compare_recording.py piece.mid recording.wav ours.wav --json out.json --plot out.png
```
