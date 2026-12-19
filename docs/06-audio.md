# 06 — Audio

## Synthesis

[`rustysynth`](https://docs.rs/rustysynth) — a pure-Rust SF2 synthesizer,
MIT-licensed, no C dependency, and usable for both real-time and offline
rendering. That last property matters: the same synth renders the preview and
the export, so exported audio matches what was previewed.

FluidSynth would sound marginally better but is LGPL, which conflicts with
shipping a permissively-licensed static binary. `oxisynth` is the other pure-
Rust option; `rustysynth` has broader adoption and fewer dependencies, which
fits the "small" principle better.

### The built-in piano: a sampled concert grand

The default sound is the Salamander Grand Piano V3 (a Yamaha C5 recorded by
Alexander Holm, CC-BY 3.0), packed by `tools/build_grand.py` into
`assets/grand.pvgrand`: 30 sampled notes, a minor third apart, at 6
velocity layers, stereo, Vorbis-compressed to 10 MB. On start
`pv-audio/src/grand.rs` decodes it in parallel (about a second on four
cores, off the UI thread) into an in-memory SF2 the same synthesizer plays.
`rustysynth` reads SF2 only, hence the small container of our own.

What makes it sound like a grand rather than a sampler:

- **Decay as recorded.** Each sample keeps its first seconds as recorded
  (6 s in the bass down to 1.5 s at the top), then a short loop crossfaded
  in, with the envelope continuing the decay rate measured at that point.
  Held notes fade the way the real string did instead of sustaining.
- **Dampers.** Releasing a key stops the string quickly but not instantly:
  1.6 s in the bass, falling to 0.3 s in the treble. Keys from F#6 up have
  no dampers on a real grand, and here they ring on to their natural decay.
- **Tuning.** Every sample is measured and retuned to a stretched
  concert-grand curve (C8 +25 cents; the bass follows a professional
  retuning of the same recordings), not to the slightly uneven tuning of the
  session.
- **Touch.** A velocity curve maps MIDI velocity onto the six layers the
  way a pianist's dynamics span pp to ff.
- **Pedals.** Sustain lets every string ring; sostenuto (CC 66) holds only
  the keys down when it was pressed; una corda (CC 67) softens. With the
  sustain pedal, notes ring for the time a grand's string actually does,
  not as long as the pedal is held.

If the asset is missing (a stripped-down build), the synthesized piano from
`pv-audio/src/piano.rs` is used instead. Any SF2 replaces either one.

### The room and loudness

After the synthesizer, every sample goes through `pv-audio/src/master.rs`:

1. **The hall.** An 8-line feedback delay network with early reflections
   and high-frequency damping. Four rooms: *Dry*, *Recital room*, *Concert
   hall* (the default: about 2 s, heard from a good seat) and *Cathedral*.
   It is kept deliberately modest: it should sound like the piano is in a
   room, not like an effect.
2. **A limiter.** Stereo-linked peak limiter with 2 ms lookahead and a
   -1 dBFS ceiling. It only acts on the loudest chords of the loudest
   pieces: Islamey, at -15.6 LUFS, hits the ceiling on 0.001% of samples;
   a Chopin nocturne never does. Nothing clips, and nothing is compressed
   that a listener would notice.

The master gain is set so piano music lands around -18 to -22 LUFS, the
range of commercial classical recordings, leaving the dynamics of the
playing intact. Preview and export run the same chain, so an exported
video sounds exactly like the preview.

## Output

[`cpal`](https://docs.rs/cpal) for cross-platform output — WASAPI, CoreAudio,
ALSA/JACK. Buffer size is configurable; default 512 frames at 48 kHz, about
10.7 ms, which is a reasonable compromise between latency and underrun safety
on typical consumer hardware. Live mode lowers it — see
[Live mode](07-live-mode.md).

## The audio thread contract

The callback runs on a real-time deadline. Miss it and the user hears a
click, which is far more noticeable than a dropped video frame. So the
callback may not:

- allocate or free
- take a lock
- perform I/O of any kind, including logging
- call anything that might do the above internally

Everything it needs is preallocated at load. It communicates outward through
atomics and inward through a lock-free SPSC ring buffer (`rtrb`):

```rust
/// Main thread -> audio thread. Never blocks either side.
enum AudioCommand {
    Seek { sample: u64 },
    Play, Pause,
    SetVolume(f32),
    SetTrackMute(TrackMask),
    NoteOn { pitch: u8, velocity: u8 },   // live mode
    NoteOff { pitch: u8 },
}
```

Commands that would allocate — loading a different SoundFont, replacing the
score — are handled by preparing the new object on another thread and
sending it over, so the audio thread only moves a pointer. The object it
replaces is sent back through a second ring buffer and dropped on the main
thread, never in the callback. Seeks carry their controller "chase" state
(pedal, program, bend in effect at the seek point), computed off the audio
thread, so jumping into a pedaled passage sounds right.

## Sequencing

The audio thread owns the playhead and emits note events inside the
callback's buffer rather than at its boundary. Quantizing note starts to the
512-sample buffer would put notes up to 10 ms early or late, audible on fast
passages as a loss of crispness. Events land on the synth's internal 64-sample
block instead — 1.3 ms at 48 kHz, well below audibility.

Within a callback of `n` frames:

```
for each note event in [playhead, playhead + n):
    render audio up to the event's exact sample offset
    apply the event to the synth
render the remainder
publish playhead + n  (atomic, Release ordering)
```

The note events come from a forward cursor into the `NoteTable`, which is
sorted by start time — so this is a pointer walk, not a search. Seeking
resets the cursor via binary search, which happens on the main thread and
arrives as a command.

## Clock publication

```rust
// Audio thread, end of callback:
playhead_samples.store(new_position, Ordering::Release);

// Render thread, start of frame:
let t = playhead_samples.load(Ordering::Acquire) as f64 / sample_rate as f64;
```

Release/Acquire rather than Relaxed so that any state the audio thread wrote
before publishing — the current key-press array, for instance — is visible to
the renderer that reads the new playhead. With Relaxed the renderer could see
a new playhead alongside stale key states, which would show up as keys
lighting a frame late, intermittently.

This is also where the audio/video sync guarantee lives: the renderer draws
whatever the audio thread says has played. It cannot drift, because there is
only one source of truth.

### Output latency compensation

`cpal` reports the stream's output latency. Sound the user hears at wall time
`T` was generated by the callback some milliseconds earlier. To make the
visuals line up with what's *heard* rather than what's been *computed*, the
renderer subtracts that latency from the playhead before drawing. Without
this correction the visuals run consistently ahead of the audio by the buffer
size — small, but on percussive attacks it's perceptible, and it's the kind
of wrongness people feel without being able to name.

## Offline rendering for export

Export doesn't use `cpal` at all. The synth runs as fast as the CPU allows,
writing to a WAV that the muxer picks up:

- Render in blocks, applying the same sample-accurate sequencing
- Deterministic: same input, same bytes out, every time
- Typically 50-100x faster than real time, so audio is never the bottleneck
- 32-bit float internally; dithered to 16-bit or kept as float depending on
  the output container

Because the sequencing logic is shared with the real-time path rather than
reimplemented, exported audio and previewed audio can't drift apart — the
usual failure mode where an export subtly differs from what was auditioned.

## Metronome and lead-in

Optional click track, synthesized directly rather than sampled. Useful for
live mode and for verifying sync. Excluded from export by default, since
almost nobody wants a metronome in the final video, but available as a
toggle.
