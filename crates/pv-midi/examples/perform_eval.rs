//! Scores the performance model against real pianists.
//!
//! `cargo run --release -p pv-midi --example perform_eval -- --human A.mid ... --notation B.mid ...`
//!
//! 1. Detection: performances should read as human, notation as mechanical.
//! 2. Dynamics: on a performance flattened to its local average velocity
//!    (what a notation file's dynamic markings give), do the rules move
//!    each note the way the pianist did? Pearson r between the model's
//!    deviation and the pianist's, and the pianist's own voicing by role.
//! 3. Pedal: with the pianist's pedal removed, how often does the model's
//!    pedal agree with theirs (sampled every 50 ms while notes sound)?
use pv_core::perform::{analyze, eval};
use pv_core::{ControlKind, NoteTable, Score};

fn load(p: &str) -> Option<Score> {
    pv_midi::parse(&std::fs::read(p).ok()?).ok()
}

fn pearson(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len() as f64;
    let (ma, mb) = (a.iter().sum::<f64>() / n, b.iter().sum::<f64>() / n);
    let cov: f64 = a.iter().zip(b).map(|(x, y)| (x - ma) * (y - mb)).sum();
    let va: f64 = a.iter().map(|x| (x - ma).powi(2)).sum();
    let vb: f64 = b.iter().map(|y| (y - mb).powi(2)).sum();
    cov / (va * vb).sqrt().max(1e-12)
}

fn pedal_down(controls: &[pv_core::Control], t: f64) -> bool {
    let mut down = false;
    for c in controls {
        if c.time > t {
            break;
        }
        if let ControlKind::Controller { number: 64, value } = c.kind {
            down = value >= 64;
        }
    }
    down
}

fn main() {
    let mut mode = "";
    let (mut human, mut notation) = (Vec::new(), Vec::new());
    for a in std::env::args().skip(1) {
        match a.as_str() {
            "--human" | "--notation" => mode = if a == "--human" { "h" } else { "n" },
            _ if mode == "h" => human.push(a),
            _ => notation.push(a),
        }
    }
    let mut wrong = 0;
    for (files, want) in [(&human, false), (&notation, true)] {
        for f in files {
            if let Some(s) = load(f) {
                let a = analyze(&s);
                if a.mechanical != want {
                    wrong += 1;
                    eprintln!("misread {f}: {a:?}");
                }
            }
        }
    }
    for f in human.iter().chain(&notation) {
        if let Some(s) = load(f) {
            let (a, b, c) = eval::texture(&s);
            let name = std::path::Path::new(f).file_stem().unwrap().to_string_lossy().into_owned();
            println!(
                "texture {name:<40} per onset {a:4.2}  sounding {b:4.1}  left-hand steps {c:4.2}"
            );
        }
    }
    println!(
        "detection: {} of {} files right",
        human.len() + notation.len() - wrong,
        human.len() + notation.len()
    );

    let (mut rs, mut agree, mut role_dev) = (Vec::new(), Vec::new(), [(0f64, 0usize); 3]);
    for f in &human {
        let Some(real) = load(f) else { continue };
        let n = real.notes.as_slice();
        // Flatten to the local average: 4-second windows.
        let mut flat = n.to_vec();
        for (i, x) in flat.iter_mut().enumerate() {
            let w: Vec<f64> = n
                .iter()
                .filter(|m| (m.start - n[i].start).abs() < 2.0)
                .map(|m| m.velocity as f64)
                .collect();
            x.velocity = (w.iter().sum::<f64>() / w.len() as f64).round() as u8;
        }
        let flat_score = Score { notes: NoteTable::new(flat.clone()), ..real.clone() };
        let model = eval::dynamics(&flat_score, 1.0);
        let roles = eval::roles(&flat_score);
        let fs = flat_score.notes.as_slice();
        let (mut dm, mut dr) = (Vec::new(), Vec::new());
        for (k, x) in fs.iter().enumerate() {
            // Same note in the performance: same pitch and start.
            if let Some(r) =
                n.iter().find(|m| m.pitch == x.pitch && (m.start - x.start).abs() < 1e-4)
            {
                let real_dev = r.velocity as f64 - x.velocity as f64;
                dm.push(model[k] as f64 - x.velocity as f64);
                dr.push(real_dev);
                let rr = &mut role_dev[roles[k] as usize];
                rr.0 += real_dev;
                rr.1 += 1;
            }
        }
        let r = pearson(&dm, &dr);
        rs.push(r);

        // Pedal: model's, on the score without its pedal.
        let mut no_pedal = real.clone();
        no_pedal.controls.retain(|c| !matches!(c.kind, ControlKind::Controller { number: 64, .. }));
        let mine = eval::pedal(&no_pedal).unwrap_or_default();
        let (mut same, mut total, mut real_down, mut mine_down) = (0usize, 0usize, 0usize, 0usize);
        let end = real.duration;
        let mut t = 0.0;
        while t < end {
            if n.iter().any(|m| (m.start as f64) <= t && (m.end() as f64) > t) {
                total += 1;
                let (r, m) = (pedal_down(&real.controls, t), pedal_down(&mine, t));
                real_down += r as usize;
                mine_down += m as usize;
                if r == m {
                    same += 1;
                }
            }
            t += 0.05;
        }
        let a = same as f64 / total.max(1) as f64;
        agree.push(a);
        let name = std::path::Path::new(f).file_stem().unwrap().to_string_lossy().into_owned();
        println!(
            "{name:<22} dynamics r = {r:+.2}   pedal agrees {:.0}% (down: pianist {:.0}%, model {:.0}%)",
            a * 100.0,
            100.0 * real_down as f64 / total.max(1) as f64,
            100.0 * mine_down as f64 / total.max(1) as f64
        );
    }
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
    println!(
        "mean dynamics r = {:+.3}, mean pedal agreement {:.1}%",
        mean(&rs),
        mean(&agree) * 100.0
    );
    let names = ["melody", "bass", "inner"];
    for (i, (s, c)) in role_dev.iter().enumerate() {
        println!(
            "pianists' own voicing: {} {:+.1} velocity vs the local average ({c} notes)",
            names[i],
            s / (*c).max(1) as f64
        );
    }
}
