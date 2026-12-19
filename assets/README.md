# Assets

## `grand.pvgrand`: the built-in concert grand

Samples from the **Salamander Grand Piano V3** by Alexander Holm, a Yamaha
C5 recorded with two AKG C414s in AB, licensed
[CC-BY 3.0](https://creativecommons.org/licenses/by/3.0/). Source:
<https://freepats.zenvoid.org/Piano/acoustic-grand-piano.html>.

Changes made: six of the sixteen velocity layers, each note's attack and
early decay kept as recorded and its tail looped, Vorbis-compressed. Built
by [`tools/build_grand.py`](../tools/build_grand.py):

```sh
python3 tools/build_grand.py SalamanderGrandPianoV3_44.1khz16bit/44.1khz16bit assets/grand.pvgrand
```

The program looks for this file beside itself, in `../share/piano-viz/`
(Linux packages), in `../Resources/` (macOS), or here in the repository for
builds from source. Without it, piano-viz falls back to its synthesized
piano.
