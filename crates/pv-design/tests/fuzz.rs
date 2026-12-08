//! Mutation fuzzing of Design files: whatever loads must be safe to render,
//! meaning every number finite and in range after `sanitize`.
//!
//! `PV_FUZZ_ITERS=200000 cargo test --release -p pv-design --test fuzz` for a long run.

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

const NASTY: &[&str] = &[
    "nan",
    "inf",
    "-inf",
    "-1",
    "0",
    "1e38",
    "-1e38",
    "1e-45",
    "4294967296",
    "-0.0",
    "\"\"",
    "\"#zz\"",
    "\"#ffffffffff\"",
    "[]",
    "[nan, inf]",
    "{}",
    "true",
    "\"../../etc/passwd\"",
];

fn mutate(rng: &mut Rng, src: &str) -> String {
    let mut lines: Vec<String> = src.lines().map(str::to_owned).collect();
    for _ in 0..1 + rng.below(4) {
        let i = rng.below(lines.len());
        match rng.below(4) {
            // Replace a value with something hostile.
            0 | 1 => {
                if let Some(eq) = lines[i].find('=') {
                    lines[i] = format!("{}= {}", &lines[i][..eq], NASTY[rng.below(NASTY.len())]);
                }
            }
            2 => {
                lines.remove(i);
            }
            _ => {
                let j = rng.below(lines.len());
                let dup = lines[j].clone();
                lines.insert(i, dup);
            }
        }
        if lines.is_empty() {
            break;
        }
    }
    lines.join("\n")
}

#[test]
fn hostile_values_load_safely_or_fail_cleanly() {
    let iters: usize =
        std::env::var("PV_FUZZ_ITERS").ok().and_then(|s| s.parse().ok()).unwrap_or(3000);
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    let (mut loaded, mut rejected) = (0, 0);
    for i in 0..iters {
        let (_, src) = pv_design::BUILTIN[i % pv_design::BUILTIN.len()];
        let text = mutate(&mut rng, src);
        let r = std::panic::catch_unwind(|| pv_design::from_toml(&text));
        let Ok(r) = r else { panic!("iteration {i} panicked on:\n{text}") };
        match r {
            Ok(l) => {
                loaded += 1;
                let out = pv_design::to_toml(&l.design);
                let bad: Vec<&str> = out
                    .lines()
                    .filter(|l| {
                        let l = l.to_ascii_lowercase();
                        l.contains("nan") || l.contains("inf")
                    })
                    .collect();
                assert!(bad.is_empty(), "iteration {i}: non-finite survived: {bad:?}");
                // Loading what was saved gives the same Design back.
                let again = pv_design::from_toml(&out).expect("saved Design reloads").design;
                assert_eq!(again, l.design, "iteration {i}: round trip changed the Design");
            }
            Err(_) => rejected += 1,
        }
    }
    eprintln!("{loaded} loaded, {rejected} rejected");
    assert!(loaded > iters / 10, "mutations too destructive to test anything");
}
