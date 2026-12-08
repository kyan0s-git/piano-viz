"""Write the stress-test MIDI files measured in docs/11-performance.md.

usage: gen_stress.py OUTDIR   (about 135 MB of files; standard library only)
"""
import os, random, struct, sys

def vlq(n):
    b = [n & 0x7F]; n >>= 7
    while n: b.append(0x80 | (n & 0x7F)); n >>= 7
    return bytes(reversed(b))

def track(events):
    """events: list of (abs_tick, bytes). Sorted stably."""
    events.sort(key=lambda e: e[0])
    out = bytearray(); last = 0
    for t, data in events:
        out += vlq(t - last) + data; last = t
    out += vlq(0) + b"\xff\x2f\x00"
    return b"MTrk" + struct.pack(">I", len(out)) + bytes(out)

def smf(tracks, tpq=480, fmt=1):
    return b"MThd" + struct.pack(">IHHH", 6, fmt, len(tracks), tpq) + b"".join(tracks)

def notes_track(notes, ch=0):
    ev = []
    for (t, d, p, v) in notes:
        ev.append((t + d, bytes([0x80 | ch, p, 0])))
        ev.append((t, bytes([0x90 | ch, p, v])))
    # note-offs before note-ons at equal tick: sort key stable by insertion -> put offs first
    ev.sort(key=lambda e: (e[0], e[1][0] & 0xF0 == 0x90))
    return ev

def write(path, data):
    open(path, "wb").write(data); print(path, len(data) // 1024, "KB")

out = sys.argv[1]; R = random.Random(1)
tempo = [(0, b"\xff\x51\x03" + (500000).to_bytes(3, "big"))]

# Black MIDI: N notes across 16 tracks, 4 minutes, dense random walks.
for n_notes, name in [(1_000_000, "black-1m"), (5_000_000, "black-5m"), (10_000_000, "black-10m")]:
    tracks = [track(list(tempo))]
    per = n_notes // 16; span = 480 * 2 * 240  # 240 s at 120 bpm
    for k in range(16):
        notes = []; p = R.randint(30, 90)
        step = span / per
        for i in range(per):
            p = min(108, max(21, p + R.randint(-3, 3)))
            notes.append((int(i * step), R.randint(10, 240), p, R.randint(30, 127)))
        tracks.append(track(notes_track(notes, k if k != 9 else 15)))
    write(f"{out}/{name}.mid", smf(tracks))

# Single track, 2M notes: hand inference worst case.
notes = []; t = 0
for i in range(2_000_000):
    t += R.choice([0, 0, 30, 60])
    notes.append((t, R.randint(30, 400), R.randint(21, 108), R.randint(20, 127)))
write(f"{out}/single-2m.mid", smf([track(list(tempo) + notes_track(notes))], fmt=0))

# 100k tempo changes, 10 per beat, plus notes.
ev = [(i * 48, b"\xff\x51\x03" + R.randint(100000, 2000000).to_bytes(3, "big")) for i in range(100_000)]
ev += notes_track([(i * 120, 100, 40 + i % 48, 90) for i in range(40_000)])
write(f"{out}/tempo-100k.mid", smf([track(ev)], fmt=0))

# 3 hours, sparse.
notes = [(i * 960, 400, 48 + (i * 7) % 36, 80) for i in range(10_800)]
write(f"{out}/long-3h.mid", smf([track(list(tempo)), track(notes_track(notes))]))

# Every key at once, 4 times a second, 2 minutes; plus sustain pedal flapping.
notes = []; ped = []
for b in range(480):
    for p in range(21, 109):
        notes.append((b * 120, 100, p, 127))
    ped.append((b * 120, bytes([0xB0, 64, 127]))); ped.append((b * 120 + 60, bytes([0xB0, 64, 0])))
write(f"{out}/allkeys.mid", smf([track(list(tempo) + ped + notes_track(notes))], fmt=0))

# Pathological: overlapping same-pitch notes, zero-length notes, missing offs.
ev = list(tempo)
for i in range(20000):
    t = i * 10
    ev.append((t, bytes([0x90, 60, 100])))  # never released, retriggered
    ev.append((t, bytes([0x90, 62, 100]))); ev.append((t, bytes([0x80, 62, 0])))  # zero length
write(f"{out}/patho.mid", smf([track(ev)], fmt=0))
