# Designing a look

A **Design** is everything about how piano-viz looks: background, notes,
keyboard, sparks, glow, camera. It's a small text file, so it can be edited
by hand, kept in version control, and shared. This guide walks through
making one; the complete list of settings, with every default, is
[`ember-classic.toml`](../../crates/pv-design/designs/ember-classic.toml).

## Start from one that's close

The quickest way in: pick the built-in Design nearest to what you want,
change it in the panel on the right until it looks right, and **Save as**.
You get a `.pvd` file (or a `.toml`, if you choose that type).

To work in a text editor instead, save as `.toml`, keep the app open, and
edit the file: every time you save, the preview updates, mid-playback. A
mistake in the file is reported with its line, and the last good version
stays on screen.

A Design only needs the settings it changes. This is a complete Design:

```toml
[meta]
name = "Night Blue"

[notes.color]
palette = ["#5aa9ff", "#b0d4ff"]
```

Everything else comes from the defaults (Ember Classic's values).

## Units

- **Pixel sizes** (corner radius, border width, particle size, glow
  height) are measured at 1080p and scale with the output. A Design looks
  the same at 720p and 4K.
- **Colors** are `"#rrggbb"`, or `"#rrggbbaa"` with transparency.
- **Intensity** above 1 is brighter than white and blooms. Bloom only
  catches what is over its `threshold`, so notes at `intensity = 1.6` glow
  and a background at 1 doesn't.
- **Times** are in seconds; angles in degrees, 90 pointing up.

## The parts

### `[meta]`

`name`, `author`, `description` (shown when picking a Design), and
`version`, the schema version (leave it at 1).

### `[background]`

`type` is `solid` (uses `color`), `gradient` (uses `[[background.stops]]`,
`angle`, `radial`), or `image` (uses `image`, `fit`, `tint`). An image path
is relative to the Design and must stay inside its folder or bundle.
`[background.reflection]` mirrors the falling notes below the keyboard.

### `[notes]` and `[notes.color]`

Shape: `corner_radius`, `border_width`, `border_color`, `margin` (gap to
the key edges), `gradient` (`none`, `along` the note, `across` it) with
`gradient_falloff`. Light: `intensity`, `opacity`, `active_boost` (how much
brighter a note is while it sounds).

Color comes from `source`:

| `source` | Each note's color |
|---|---|
| `track` | Its track's place in the list picks a `palette` entry |
| `hand` | `palette[0]` for the left hand, `palette[1]` for the right |
| `pitch_class` | One `palette` entry per note name, C to B (give it 12) |
| `velocity` | Softest to loudest, blended along the `palette` |
| `channel` | Its MIDI channel picks a `palette` entry |
| `fixed` | `palette[0]` |

For `hand`, piano-viz uses one track per hand when the file has them, and
otherwise follows each hand through the music. `split = 60` forces a single
dividing pitch instead (60 is middle C).

`velocity_brightness` makes loud notes brighter; `black_key_shade` darkens
notes on black keys so neighbouring notes read apart. `[notes.sustain_tail]`
draws the time a note rings under the pedal as a faint tail.

### `[keyboard]`

`range` is `"88"`, `"76"`, `"61"`, `"49"`, `"auto"` (fit the piece), or an
explicit `"21-108"`. `height` is a fraction of the frame; 0 hides the
keyboard entirely, for notes only. Key colors, `black_width_ratio`,
`black_length_ratio` and the `separator` between white keys shape it.
`[keyboard.pressed]` sets how a played key looks: tinted by its note,
glowing (`glow_intensity`, `glow_radius`), pushed down (`depress_pixels`).
`[keyboard.strike_line]` is the lit edge where notes meet the keys.

### `[[particles]]`

Up to four emitters; each `[[particles]]` block is one. `event` says when
it fires:

- `note_hit`: a burst of `count` sparks when a note lands
- `note_hold`: a stream of `rate` sparks a second while it's held
- `note_release`: a burst when it ends

Then motion: `speed`, `direction_degrees`, `spread_degrees`, `gravity`
(x, y; negative y pulls down), `drag`, `turbulence`. Life: `lifetime`,
`lifetime_variance`. Look: `size`, `size_curve` and `opacity_curve`
(`constant`, `shrink`, `grow`, `pulse`, `fade_out`), `intensity`,
`white_hot` (how white the spark's core is), and `color_source` (`note`,
`palette`, or `fixed` with `color`). `velocity_response` makes loud notes
throw harder.

Sparks are computed, not simulated: every frame is exact at any moment, so
scrubbing and exporting show the same sparks. The cost is that they can't
collide or react to each other.

### `[post]`

- `[post.bloom]`: glow around anything brighter than `threshold`;
  `intensity`, `radius` (0 tight, 1 wide), `tint`
- `[post.tonemap]`: how bright light becomes a picture; `operator` (`agx`
  keeps color in highlights, `aces` is filmic and punchy, `reinhard` is
  gentle, `none` clips), `exposure` in stops, `saturation`
- `[post.vignette]`, `[post.grain]`, `[post.chromatic_aberration]`: the
  finishing touches; each has `enabled` and an `amount`

### `[camera]` and `[layout]`

`zoom`; `[camera.shake]` jolts the picture on loud notes; `[camera.drift]`
sways it slowly. Both are off in the built-ins and stop entirely when
someone turns on Reduce motion (exports keep them).

`lookahead` is how many seconds of the future are on screen: more makes
notes shorter and the piece easier to read ahead. `direction` is `down`
(falling onto the keys) or `up` (rising from them).

## Sharing

**Save as** a `.pvd` to share: one file holding `design.toml` and an
`assets/` folder with any background image. Anyone can open it in the app
or use it from the command line:

```sh
pv render piece.mid -d "Night Blue.pvd"
```

A folder with a `design.toml` (and its images beside it) works the same
way, and so does that folder zipped and renamed to `.pvd`.

Designs are files from strangers, so piano-viz treats them that way: image
paths can't leave the Design's folder, a `.pvd` is checked before anything
is unpacked, unknown settings are ignored with a note, and every number is
clamped to a range the renderer handles. A Design can't run code.
