# Using piano-viz

piano-viz turns a piano MIDI file into falling notes over a lit keyboard,
plays it with a built-in piano, and renders it to video. This page covers
the app and the `pv` command line. For making your own look, see
[Designing a look](designs.md).

## Opening music

Drop a `.mid` file on the window, or use **File > Open MIDI** (`Ctrl O`).
Recently opened files are under **File > Open recent**. Big files (millions
of notes) load in the background; the app stays usable meanwhile.

The app opens to a start screen: open a file, pick one of your recent
files, try the demo (Bach's Prelude in C), or play live. After that it
reopens the last piece you had open, and the SoundFont you used, paused
at the start. Nothing starts playing until you press play. **File > Start
screen** goes back to it.

### How the file is played

MIDI files come in two kinds. Recordings of a pianist (from a digital
piano, or a dataset like MAESTRO) already have a performance in them.
Files typed in from the score have every note on the grid at one or two
loudnesses, and played as written they sound mechanical. **Playing**
(under Sound) decides what happens:

- **Like a pianist** (the default): every file is cleaned of mistakes
  (notes doubled by a sequencer, accidental grazes, keys stuck down for
  minutes). Notation files are then played the way a pianist would: the
  melody voiced above the accompaniment and the bass below it, phrases
  shaped, the downbeats weighted, a little give in the timing at the ends
  of phrases and at the very end, legato between melody notes, and pedal
  where the texture wants it. Recordings play as recorded.
- **Always expressive**: the same, even for recordings.
- **As written, cleaned**: only the mistakes are fixed.
- **Exactly the file**: nothing is changed.

**Expression** (with **All** settings shown) sets how much: 100% is
natural, more is more romantic. The original file is never altered;
exports and the preview play the same thing.

Files where both hands share one track (recordings from a digital piano,
for instance) still get hand colors: piano-viz follows each hand through
the piece. Where the file has one track per hand, those tracks are used.

## Playing and moving around

| Key | Does |
|---|---|
| `Space` | Play, pause |
| `←` `→` | Back or forward a beat; with `Shift`, a bar |
| `Home` `End` | Start, end |
| `J` `K` `L` | Back five seconds, stop, play |
| `[` `]` | Mark the loop's start and end |
| `Ctrl L` | Loop on or off |
| `1` to `9` | Solo a track, again to unsolo |
| `F11` or a double-click | Presentation: the picture only, full screen |
| `\` | Hide or show the side panels |
| `F3` | Frame rate, note counts, audio latency |
| `Ctrl Z`, `Ctrl Shift Z` | Undo, redo a change to the look |

The timeline at the bottom shows how busy the piece is from start to end.
Click or drag it to move; `Shift`-drag to mark a loop.

**Tempo** is the percentage next to the loop button. Click it to set any
tempo from 25% to 200%, by slider, typed percentage, or a target BPM; pitch
doesn't change. **Key** moves the whole piece up or down by semitones,
picture and sound together; click the word **Key** to put it back. Both
apply to exports too.

`Tab` moves between controls, and `Space` or `Enter` presses the one with
the focus. While a control has the focus, the playback keys leave it alone.

## Tracks

Each track has a color swatch, its note count, an eye (show its notes) and
a speaker (hear it). Click a name to solo it. Right-click a name to move it
up or down the list, which changes which palette color it gets, or to put
its color back. **Colors** at the top of the list recolors every track at
once.

## The look

The panel on the right edits the current **Design**. It opens on
**Essentials**: pick a style, then adjust color, brightness, glow, sparks,
how far ahead notes are shown, and the keyboard's size. **All** shows every
setting: note shapes, each spark emitter, the keyboard, the background,
camera motion. Every change shows immediately. Search finds a setting by
name; right-clicking a setting's name resets it.

Five Designs come with the app:

- **Ember Classic**: warm sparks on a dark field
- **Aurora**: cool light over a night sky
- **Neon**: saturated color on black with hard glow
- **Minimal**: flat colors on a light background
- **Print**: black on white, no effects

**Save as** keeps your look as a `.pvd` file, which carries any background
image with it, so you can share it in one file. Open one with **Open**, or
drop it on the window. A Design saved as `.toml` is plain text; edit it in
any editor and the preview follows as you save.

Very dense pieces (black MIDI) are drawn simpler: thinner sparks, no note
borders, softer glow, and the app says so. Otherwise they would turn the
screen white and the frame rate to a crawl.

## Sound

The built-in sound is a sampled concert grand (a Yamaha C5 from the
Salamander Grand Piano). It decays and damps like a real grand, honours
the sustain, sostenuto and soft pedals, and plays in a concert hall.
**Room** changes the space: dry, a recital room, a concert hall, or a
cathedral. A limiter keeps the loudest chords from distorting without
touching anything else.

For another sound, load any SoundFont (`.sf2`) with **Load SoundFont** or
by dropping it on the window; it is remembered for next time. **Use the
built-in piano** in the File menu goes back. **Every track on piano**
ignores the instruments the file asks for; turn it off to hear them (with
a SoundFont that has them).

## Exporting a video

**Export** (top right, or `Ctrl R`) opens the export settings. The preview
is already framed to the export's shape, and the export draws exactly what
the preview shows, frame for frame.

| Format | For |
|---|---|
| MP4, H.264 | Everything: uploads, phones, editors |
| MP4, H.265 | Smaller files, newer players |
| ProRes 4444 | Video editors; keeps transparency |
| WebM, VP9 | The web; keeps transparency |
| FFV1 | Lossless archive |
| PNG frames | One image per frame and a WAV; needs nothing else installed |

Video formats need [ffmpeg](https://ffmpeg.org) installed; the dialog says
whether it was found. **Smoothing** renders larger and scales down for
cleaner edges, at the cost of time. **Range** exports the whole piece, the
loop, or a stretch you type in. A transparent background is for laying the
notes over other footage.

## Playing live

**Play live** turns the picture around: notes rise from the keys as you
play. Play with:

- **A MIDI keyboard**: pick it from the device list (several can play at
  once). If it's unplugged, it reconnects by itself when it's back, and it
  is remembered next time.
- **The computer keyboard**: `A` to `K` are the white keys from C, the row
  above the black keys. `Z` and `X` change octave, `Space` is the pedal.
- **The mouse**: click and slide across the keys on screen.

**Record** captures what you play; when you stop, it becomes the loaded
piece, to watch, restyle, export or save as MIDI (**File > Save MIDI**).

**Play along with the piece** keeps the loaded piece falling and playing
while you play over it; your keys light in a color of their own.

**Touch** suits the curve to your keyboard: **Soft** if you have to strike
hard to be heard, **Hard** if it's too loud too easily, **Fixed** for one
loudness. **Channel** listens to one MIDI channel only, for keyboards that
send their zones on separate channels. **Low latency** halves the audio
delay (about 5 ms) with a higher chance of clicks on a busy computer.

If the picture seems early or late against the sound, **Calibrate** plays
a click every beat and flashes a key; slide until the two land together.

## Comfort

- **View > Reduce motion** stops camera shake and drift in the preview, and
  the interface's own animation. Exports still follow the Design.
- **View > Interface size** (or `Ctrl +`, `Ctrl −`) scales the interface.
- Everything above is remembered between runs: the look, volume, devices,
  calibration, export settings, panel layout.

## The command line

`pv` does what the app does, without a window: useful for batches and
scripts.

```sh
pv render piece.mid                         # piece.mp4 beside it, 1080p60
pv render piece.mid -d neon -s 3840x2160 -o piece-4k.mp4
pv render piece.mid -f png --alpha -o frames/     # transparent PNGs + audio.wav
pv render piece.mid --from 30 --to 45 --fps 30    # a fifteen-second clip
pv batch ./midi --out ./videos -d minimal   # every MIDI file in a folder
pv still piece.mid -t 42 -o cover.png       # one frame, for a thumbnail
pv audio piece.mid -o piece.wav             # just the sound
pv inspect piece.mid                        # tracks, length, notes, warnings
pv designs                                  # the built-in Designs
```

`-d` takes a built-in name, a `.toml`, a `.pvd` or a Design folder. Every
command also takes:

```sh
--playing pianist|expressive|clean|exact   # how the file is played
--expression 1.2                           # how much expression
--transpose -2                             # semitones
--tempo 85                                 # percent of the written tempo
--room dry|studio|hall|cathedral           # render and audio only
```

Run `pv help <command>` for every option.

## Where things are kept

Settings live in `piano-viz/settings.toml` under your config folder
(`~/.config` on Linux, `~/Library/Application Support` on macOS,
`%APPDATA%` on Windows). An edited look you haven't saved is kept beside
it as `design.toml`, so closing the app doesn't lose it.
