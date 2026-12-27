//! The times of the phases of `cargo xtask ci --step kiln`
//! (`spec/harness.md` "CI", WP-6766): one line when a phase ends, so that a
//! job cancelled by its time limit still shows where its time went, and a
//! table of all of them at the end.

use std::fmt::Write as _;
use std::io::Write;
use std::time::{Duration, Instant};

/// The phases that ended, in the order they ran, and where each one's line
/// goes when it ends.
#[derive(Debug)]
pub struct Phases<W> {
    out: W,
    ended: Vec<(&'static str, Duration)>,
}

impl<W: Write> Phases<W> {
    pub fn new(out: W) -> Self {
        Phases { out, ended: Vec::new() }
    }

    /// Runs one phase, records its time and prints it. A line that cannot be
    /// written fails no phase.
    pub fn time<T>(&mut self, name: &'static str, run: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        let result = run();
        let took = start.elapsed();
        let _ = writeln!(self.out, "xtask ci: kiln phase: {name}: {:.1}s", took.as_secs_f64());
        self.ended.push((name, took));
        result
    }

    /// The table: each phase's seconds and its share of their sum, in the
    /// order they ran. `shard` is empty or `, shard K/N`. Empty when no
    /// phase ran.
    pub fn table(&self, shard: &str) -> String {
        if self.ended.is_empty() {
            return String::new();
        }
        let total: f64 = self.ended.iter().map(|(_, took)| took.as_secs_f64()).sum();
        let mut s = format!("xtask ci: kiln phases{shard}: {total:.1}s\n");
        for (name, took) in &self.ended {
            let secs = took.as_secs_f64();
            let percent = if total > 0.0 { 100.0 * secs / total } else { 0.0 };
            let _ = writeln!(s, "  {secs:>7.1}s  {percent:>5.1}%  {name}");
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every phase that ran has its line, in run order, under their sum.
    #[test]
    fn the_table_lists_every_phase_in_run_order() {
        let of = |ended| Phases { out: std::io::sink(), ended };
        assert_eq!(of(Vec::new()).table(", shard 5/6"), "");
        let phases = of(vec![
            ("build", Duration::from_millis(78_500)),
            ("corpus", Duration::from_millis(553_650)),
            ("keys sweep", Duration::from_millis(1_184_010)),
        ]);
        assert_eq!(
            phases.table(", shard 5/6"),
            "xtask ci: kiln phases, shard 5/6: 1816.2s\n     78.5s    4.3%  build\n    553.6s   30.5%  corpus\n   1184.0s   65.2%  keys sweep\n"
        );
        // Phases too short to measure divide by no zero.
        let instant = of(vec![("build", Duration::ZERO)]);
        assert_eq!(instant.table(""), "xtask ci: kiln phases: 0.0s\n      0.0s    0.0%  build\n");
    }

    /// `time` hands the phase's result through, records it once and has
    /// printed its line when it returns: a job cancelled in a later phase
    /// still shows the ones before.
    #[test]
    fn a_timed_phase_prints_its_line_and_returns_its_result() {
        let mut phases = Phases::new(Vec::new());
        assert_eq!(phases.time("build", || Err::<(), _>("no cargo")), Err("no cargo"));
        let line = |(name, took): &(&str, Duration)| {
            format!("xtask ci: kiln phase: {name}: {:.1}s\n", took.as_secs_f64())
        };
        let printed = |phases: &Phases<Vec<u8>>| String::from_utf8(phases.out.clone()).unwrap();
        assert_eq!(printed(&phases), line(&phases.ended[0]));
        assert_eq!(phases.time("corpus", || 7), 7);
        assert_eq!(printed(&phases), phases.ended.iter().map(line).collect::<String>());
        let names: Vec<_> = phases.ended.iter().map(|(name, _)| *name).collect();
        assert_eq!(names, ["build", "corpus"]);
    }

    /// The seconds of a phase are measured: one that sleeps is recorded with
    /// at least that time and its line does not read `0.0s`.
    #[test]
    fn a_timed_phase_is_measured() {
        let mut phases = Phases::new(Vec::new());
        phases.time("build", || std::thread::sleep(Duration::from_millis(120)));
        assert!(phases.ended[0].1 >= Duration::from_millis(120));
        let printed = String::from_utf8(phases.out.clone()).unwrap();
        assert!(!printed.ends_with(": 0.0s\n"), "{printed}");
    }
}
