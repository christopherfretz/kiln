//! How a compile of the sweep ended, in the words its rows print, and
//! whether a compile over the time limit was held up (WP-6510).
//!
//! A compile that reaches the limit after using the processor for much of
//! that time ran away: its own fault, the same as a crash. One that hardly
//! used the processor was waiting, which the machine can cause: the sweep
//! starts that one a second time, and says so.
use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

use crate::util::process::Output;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum How {
    Passed,
    /// An exit status, a signal, or a process that could not be started.
    Failed,
    /// Ran out of its address-space cap.
    OutOfMemory,
    /// Over the time limit, having used the processor.
    RanAway,
    /// Over the time limit, waiting for most of it.
    HeldUp,
}

#[derive(Debug)]
pub(super) struct Ended {
    pub how: How,
    /// One line: the status or signal, the time, the end of stderr, and for
    /// a compile over the limit what its processes were doing.
    pub text: String,
    pub elapsed: Duration,
}

impl Ended {
    /// `look`: the processes at the time limit ([`look`]).
    pub fn new(out: &std::io::Result<Output>, look: Option<&Look>) -> Ended {
        let out = match out {
            Ok(out) => out,
            Err(e) => {
                let text = format!("not started: {e}");
                return Ended { how: How::Failed, text, elapsed: Duration::ZERO };
            }
        };
        let how = if out.success() {
            How::Passed
        } else if out.timed_out() {
            over_the_limit(look.and_then(|l| l.cpu), out.elapsed)
        } else if out.out_of_memory() {
            How::OutOfMemory
        } else {
            How::Failed
        };
        let mut text = out.describe_end();
        if !out.timed_out() {
            let _ = write!(text, " after {:.1}s", out.elapsed.as_secs_f64());
        }
        if how == How::OutOfMemory {
            text.push_str(" (memory cap)");
        }
        if how != How::Passed {
            let stderr = tail(&out.stderr_str());
            let stderr = if stderr.is_empty() { "empty" } else { &stderr };
            let _ = write!(text, ", stderr: {stderr}");
        }
        if let Some(look) = look {
            let _ = write!(text, "; at the limit: {}", look.text);
        }
        Ended { how, text, elapsed: out.elapsed }
    }
}

/// Which kind of time-out: [`How::RanAway`] from half of the time on the
/// processor. Without a figure it counts as held up, so it is started again,
/// and fails when that happens twice.
fn over_the_limit(cpu: Option<Duration>, elapsed: Duration) -> How {
    if cpu.is_some_and(|cpu| cpu * 2 >= elapsed) { How::RanAway } else { How::HeldUp }
}

/// The last three lines of `stderr` that are not empty, on one line.
fn tail(stderr: &str) -> String {
    let lines: Vec<&str> = stderr.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let last = &lines[lines.len().saturating_sub(3)..];
    let short: Vec<String> =
        last.iter().map(|l| l.replace('\t', " ").chars().take(200).collect()).collect();
    short.join(" | ")
}

/// What the processes of one compile are doing.
#[derive(Debug)]
pub(super) struct Look {
    /// The processor time they used; `None` where the system does not say.
    pub cpu: Option<Duration>,
    pub text: String,
}

/// Looks at the process group `group` in `/proc`: each process with its
/// processor time and major page faults, each of its threads with its state,
/// the kernel function it sleeps in and its system call; then the machine's
/// load, free memory and pressure. What cannot be read is left out.
pub(super) fn look(group: u32) -> Look {
    let mut cpu = None;
    let mut parts = Vec::new();
    for entry in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Some(stat) = Stat::read(&entry.path()).filter(|s| s.group == group) else { continue };
        *cpu.get_or_insert(Duration::ZERO) += stat.cpu;
        let mut part = format!(
            "{} cpu {:.1}s, {} major faults",
            stat.name,
            stat.cpu.as_secs_f64(),
            stat.major_faults
        );
        let tasks = std::fs::read_dir(entry.path().join("task"));
        for task in tasks.into_iter().flatten().flatten().take(8) {
            let Some(thread) = Stat::read(&task.path()) else { continue };
            let word = |file: &str| {
                let text = std::fs::read_to_string(task.path().join(file)).unwrap_or_default();
                text.split_whitespace().next().unwrap_or("?").to_owned()
            };
            let _ = write!(
                part,
                ", thread {} {} in {} (call {})",
                thread.name,
                thread.state,
                word("wchan"),
                word("syscall")
            );
        }
        parts.push(part);
    }
    if parts.is_empty() {
        parts.push("no process found".to_owned());
    }
    parts.push(machine());
    Look { cpu, text: parts.join("; ") }
}

/// The machine's load, available memory and pressure over the last minute.
fn machine() -> String {
    let read = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
    let load = read("/proc/loadavg");
    let mut text = format!("machine: load {}", load.split_whitespace().next().unwrap_or("?"));
    let meminfo = read("/proc/meminfo");
    let available = meminfo
        .lines()
        .find_map(|l| l.strip_prefix("MemAvailable:"))
        .and_then(|l| l.split_whitespace().next()?.parse::<u64>().ok());
    if let Some(kib) = available {
        let _ = write!(text, ", {} MiB available", kib / 1024);
    }
    for what in ["cpu", "io", "memory"] {
        let pressure = read(&format!("/proc/pressure/{what}"));
        if let Some(avg) = pressure.split_whitespace().find_map(|w| w.strip_prefix("avg60=")) {
            let _ = write!(text, ", {what} pressure {avg}%");
        }
    }
    text
}

/// The fields of a `/proc` `stat` file that [`look`] prints.
#[derive(Debug, PartialEq, Eq)]
struct Stat {
    name: String,
    state: String,
    group: u32,
    major_faults: u64,
    cpu: Duration,
}

impl Stat {
    fn read(dir: &Path) -> Option<Stat> {
        Stat::parse(&std::fs::read_to_string(dir.join("stat")).ok()?)
    }

    /// The name is in parentheses and can hold any character, so the fields
    /// count from the last one. Times are in hundredths of a second, on
    /// every architecture (`USER_HZ`), and include children waited for.
    fn parse(text: &str) -> Option<Stat> {
        let (head, rest) = text.rsplit_once(')')?;
        let name = head.split_once('(')?.1.to_owned();
        let fields: Vec<&str> = rest.split_whitespace().collect();
        let number = |at: usize| fields.get(at)?.parse::<u64>().ok();
        let ticks = number(11)? + number(12)? + number(13)? + number(14)?;
        Some(Stat {
            name,
            state: (*fields.first()?).to_owned(),
            group: u32::try_from(number(2)?).ok()?,
            major_faults: number(9)?,
            cpu: Duration::from_millis(ticks * 10),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_out_is_judged_by_its_processor_time() {
        let s = Duration::from_secs;
        assert_eq!(over_the_limit(Some(s(590)), s(600)), How::RanAway);
        assert_eq!(over_the_limit(Some(s(300)), s(600)), How::RanAway);
        assert_eq!(over_the_limit(Some(s(299)), s(600)), How::HeldUp);
        assert_eq!(over_the_limit(Some(s(0)), s(600)), How::HeldUp);
        assert_eq!(over_the_limit(None, s(600)), How::HeldUp);
    }

    #[test]
    fn stderr_is_cut_to_its_end() {
        assert_eq!(tail(""), "");
        assert_eq!(tail("one\n\n  two\t2\nthree\nfour\n"), "two 2 | three | four");
        assert_eq!(tail(&"x".repeat(1000)).len(), 200);
    }

    #[test]
    fn stat_fields_count_from_the_last_parenthesis() {
        let text = "42 (a) R (b) D 1 40 40 0 -1 4194304 900 0 7 0 120 30 5 1 20 0 2 0 99 0 0";
        let stat = Stat::parse(text).unwrap();
        let cpu = Duration::from_millis(1560);
        let name = "a) R (b".to_owned();
        assert_eq!(stat, Stat { name, state: "D".to_owned(), group: 40, major_faults: 7, cpu });
        assert_eq!(Stat::parse("42 (cut"), None);
        assert_eq!(Stat::parse("42 (short) R 1 2"), None);
    }
}
