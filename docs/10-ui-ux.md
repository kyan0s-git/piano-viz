# 10 — UI & UX

## Toolkit

`egui`, rendered through the same `wgpu` device as the scene. One device, one
frame, no compositing seam and no second graphics stack in the binary.

`egui` is not the prettiest toolkit available, and it's a deliberate trade:
it's small, it has no platform dependencies, it draws through our existing
device, and it's immediate-mode, which suits a UI whose panels are almost
entirely sliders bound to live state. A retained-mode toolkit would mean
keeping widget state in sync with Design state, which is exactly the busywork
immediate mode removes.

A web UI (TypeScript in a webview, as Tauri or Electron would host it) was
considered during the redesign and rejected on the same grounds: the preview
is a `wgpu` surface, so a webview would either copy every frame into the
page or layer two windows, and it brings a browser engine's memory and
startup with it. The look a web stack would have bought is instead built
here: chosen type, drawn icons, a real palette.

## Visual language

The chrome is quiet so the preview carries the color.

- **Neutrals**: one warm-graphite ramp (`ui/theme.rs`): deepest for the
  panels, a step up for cards and inputs, hairlines at 8% of the text
  color. Three text roles: primary, secondary, muted.
- **Accent**: ember `#ff8a3d`, from the default Design. Used for the
  Export button, the playhead, the played part of the timeline and the
  export progress bar. Selection and toggles are neutral surface steps.
- **Type**: Inter (regular and medium) for words, JetBrains Mono for
  figures: times, counts, frame numbers, CRF. Sentence case, no uppercase
  labels. Fonts are subset to the characters used: 141 KB for all three,
  replacing egui's 1.3 MB default set.
- **Icons**: drawn as paths after lucide's 24-unit grid at a 1.5 stroke
  (`ui/icons.rs`), 16 px in a 28 px (or 24 px) button. No icon font.
- **Spacing**: a 4 px grid. Rows are 28 px; section labels have 24 px above
  and 8 below; panels have 16 px padding.
- **Signature**: note colors are picked from key-shaped swatches, square
  at the top and rounded at the tip, wherever a note color is chosen.
- **Timeline**: the piece's note density drawn as a mirrored silhouette,
  lit in the accent up to the playhead.
- **Switches** replace checkboxes for settings; messages are cards with a
  hairline, and an error carries a small red dot rather than red text.

## Layout

```
┌──────────────────────────────────────────────────────────────────────┐
│  File   Edit   View   Render   Help                              ─ □ ✕│
├────────────┬──────────────────────────────────────────┬──────────────┤
│            │                                          │              │
│  TRACKS    │                                          │   DESIGN     │
│            │                                          │              │
│ ● Right H. │                                          │ ▸ Background │
│ ● Left H.  │              PREVIEW                     │ ▾ Notes      │
│ ○ Perc.    │                                          │   Radius  ▬▬ │
│            │                                          │   Border  ▬  │
│  ────────  │                                          │   Glow    ▬▬▬│
│  Design    │                                          │ ▸ Keyboard   │
│  Ember ▾   │                                          │ ▸ Particles  │
│            │                                          │ ▸ Post       │
│            │                                          │ ▸ Camera     │
├────────────┴──────────────────────────────────────────┴──────────────┤
│  ▶  ⏮ ⏭   0:42 / 3:15  ├──────●────────────────────┤  🔁  1.0x  🔊  │
└──────────────────────────────────────────────────────────────────────┘
```

Side panels collapse; the preview is the point and should be able to fill the
window. `View → Presentation` gives a borderless fullscreen preview, which is
what you want when showing someone the result or capturing with OBS.

## Preview viewport

- Renders at the Design's aspect ratio with letterboxing, so what's on screen
  is framed exactly as the export will be. A preview that fills a differently-
  shaped window is actively misleading about composition.
- Optional safe-area guides for title/action, for anyone composing overlays
- Performance HUD (`F3`): fps, frame time, visible notes, live particles,
  GPU memory
- Scroll to zoom, middle-drag to pan, `0` to reset

## Timeline

More than a progress bar, because scrubbing is how people navigate:

- A density strip showing note activity over the whole piece — this is what
  makes a section findable at a glance rather than by hunting
- Drag to scrub, with the visuals updating live. [Stateless
  particles](05-particles.md) are what make this instant rather than a stall
- Loop region: shift-drag on the timeline, or `[` and `]` to set it from the
  playhead
- Bar/beat markers from the tempo map
- Click a track's row to solo it temporarily

## Track panel

Per track: color swatch (click to override, right-click the name to reset),
a `notes` toggle for visibility, a `sound` toggle for mute, and the name —
click it to solo. Visibility and sound are independent: hide a hand's notes
and still hear it, or the reverse. (Reordering tracks' draw order is still
to do.)

Bulk actions: assign a palette across all tracks, reset overrides, auto-split
hands.

## Design inspector

Collapsible sections mirroring the [Design schema](09-design-format.md), so
the GUI and the file format teach each other. Someone who learns the panel
can read the TOML, and vice versa.

- Sliders with numeric entry — drag for feel, type for precision
- Color pickers with an eyedropper and recent swatches
- Curve editors for size/opacity envelopes
- Every control has a reset-to-default affordance
- Changes apply live; no Apply button
- Undo/redo across all Design edits (`Ctrl+Z` / `Ctrl+Shift+Z`)

A search field over all parameters. With this many controls, remembering
which section holds "chromatic aberration" is a real cost, and search is much
cheaper to build than a perfect taxonomy.

## Preview

Click the picture to play or pause; double-click for presentation mode.
While nothing moves — paused, no animation, no input — the app stops
redrawing entirely and idles at 0% CPU.

## Render dialog

Range, resolution, framerate, preset, supersampling, output path, estimated
file size. Then progress with a live thumbnail, ETA, and cancel.

The ffmpeg check runs when the dialog opens, not when rendering starts — so a
missing encoder is discovered immediately, with the PNG-sequence fallback
offered right there rather than after a wasted wait.

## Keyboard shortcuts

Conventional where conventions exist; video-editor conventions where they
apply, since that's the neighboring tool for this audience.

| Key | Action |
|---|---|
| `Space` | Play / pause |
| `J` `K` `L` | Rewind / stop / forward (shuttle) |
| `←` `→` | Step one beat (`Shift` for a bar) |
| `Home` `End` | Start / end |
| `[` `]` | Set loop in / out |
| `Ctrl+L` | Toggle loop |
| `Ctrl+O` | Open MIDI |
| `Ctrl+R` | Render |
| `Ctrl+Z` / `Ctrl+Shift+Z` | Undo / redo |
| `F3` | Performance HUD |
| `F11` | Presentation mode |
| `\` | Toggle side panels |
| `Ctrl+Q` | Quit |
| `Tab` | Move focus between controls; `Space` and `Enter` press the focused one |
| `1`-`9` | Solo track N |

## First run

The first two minutes decide whether someone keeps the app, so this is
designed rather than left to chance:

1. The window opens on a start screen, not an empty grey window: one
   primary action (*Open a MIDI file*), recent files, the demo, and live
   play. It is drawn as a still picture of the app (a lit chord on a dim
   keyboard), so it costs nothing while it waits
2. Later launches reopen the last piece and SoundFont, paused. Nothing ever
   plays until the user asks: sound that starts on its own is the most
   startling thing an app can do
3. Drag-and-drop anywhere in the window loads
4. Everything works at defaults. The inspector opens on *Essentials*, six
   settings and a style list; *All* is one click away and remembered

No tour, no modal, no account. The Embers quick-start pitch was "a video in
under two minutes," and matching that means the software must be useful
before it is configured.

## Accessibility

- Keyboard navigation: `Tab` moves focus through every control, `Space`
  and `Enter` press it, arrows move sliders. Playback shortcuts step aside
  while a control has focus
- View > Reduce motion stops camera shake and drift in the preview, the
  part of this app most likely to cause trouble, and the interface's own
  animations. Exports still follow the Design
- UI scale follows the system DPI setting, with View > Interface size (and
  `Ctrl +`, `Ctrl −`) on top; both are remembered
- The **Minimal** and **Print** Designs exist partly for contrast needs
- Colorblind-safe default palettes; track colors are always also labeled by
  name, never encoded by color alone
