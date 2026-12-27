//! The times of the phases of `cargo xtask ci --step kiln`
//! (`spec/harness.md` "CI", WP-6766): one line when a phase ends, so that a
//! job cancelled by its time limit still shows where its time went, and a
//! table of all of them at the end.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

/// The phases that ended, in the order they ran.
#[derive(Debug, Default)]
pub struct Phases(Vec<(&'static str, Duration)>);

impl Phases {
    /// Runs one phase, records its time and prints it.
    pub fn time<T>(&mut self, name: &'static str, run: impl FnOnce() -> T) -> T {
        self.time_to(name, run, &mut std::io::stderr())
    }

    fn time_to<T>(
        &mut self,
        name: &'static str,
        run: impl FnOnce() -> T,
        out: &mut impl std::io::Write,
    ) -> T {
        let start = Instant::now();
        let result = run();
        let took = start.elapsed();
        writeln!(out, "xtask ci: kiln phase: {name}: {:.1}s", took.as_secs_f64())
            .expect("failed to write the phase time");
        self.0.push((name, took));
        result
    }

    /// The table: each phase's seconds and its share of their sum, in the
    /// order they ran. `shard` is empty or `, shard K/N`. Empty when no
    /// phase ran.
    pub fn table(&self, shard: &str) -> String {
        if self.0.is_empty() {
            return String::new();
        }
        let total: f64 = self.0.iter().map(|(_, took)| took.as_secs_f64()).sum();
        let mut s = format!("xtask ci: kiln phases{shard}: {total:.1}s\n");
        for (name, took) in &self.0 {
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
        assert_eq!(Phases::default().table(", shard 5/6"), "");
        let phases = Phases(vec![
            ("build", Duration::from_millis(78_500)),
            ("corpus", Duration::from_millis(553_650)),
            ("keys sweep", Duration::from_millis(1_184_010)),
        ]);
        assert_eq!(
            phases.table(", shard 5/6"),
            "xtask ci: kiln phases, shard 5/6: 1816.2s\n     78.5s    4.3%  build\n    553.6s   30.5%  corpus\n   1184.0s   65.2%  keys sweep\n"
        );
        // Phases too short to measure divide by no zero.
        let instant = Phases(vec![("build", Duration::ZERO)]);
        assert_eq!(instant.table(""), "xtask ci: kiln phases: 0.0s\n      0.0s    0.0%  build\n");
    }

    /// A cancelled job may never print the table. Even a failed phase
    /// must print its own time before control returns to the caller.
    #[test]
    fn a_phase_prints_its_time_when_it_ends() {
        let mut phases = Phases::default();
        let mut log = Vec::new();
        let result = phases.time_to("keys sweep", || Err::<(), _>("failed"), &mut log);
        assert_eq!(result, Err("failed"));
        let seconds = phases.0[0].1.as_secs_f64();
        assert_eq!(log, format!("xtask ci: kiln phase: keys sweep: {seconds:.1}s\n").as_bytes());
    }

    /// `time` hands the phase's result through and records it once.
    #[test]
    fn a_timed_phase_is_recorded_and_returns_its_result() {
        let mut phases = Phases::default();
        assert_eq!(phases.time("build", || Err::<(), _>("no cargo")), Err("no cargo"));
        assert_eq!(phases.time("corpus", || 7), 7);
        assert_eq!(phases.0.iter().map(|(name, _)| *name).collect::<Vec<_>>(), ["build", "corpus"]);
    }
}
