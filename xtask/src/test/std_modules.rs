//! Per-run shared BMI cache for libc++'s `std` and `std.compat` modules
//! (`spec/harness.md` "Shared standard module cache").
//!
//! Compiling libc++'s `std.cppm` from source in a debug build of kiln is
//! expensive, and single-step in-process compilation
//! (`-fmodule-file=std=.../std.cppm`) can exceed the 120 s compile timeout
//! under load. For tests whose `module:` lines name libc++'s `std.cppm` or
//! `std.compat.cppm` (unless the test opts out with `//@ no-module-cache`),
//! the harness precompiles each distinct configuration once per run into
//! `<scratch>/std-modules/m<N>/` and hands the prebuilt `.pcm` (and `.o`
//! for `run` tests) to every matching test.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use super::super::host_error;
use super::Problem;
use super::directives::{CompilerKind, TestSpec};

/// Every input that can affect a prebuilt libc++ `std` or `std.compat`
/// module file (and its object file when `need_object` is set).
///
/// Any difference in compiler executable, compiler kind, LLVM toolchain dir,
/// module name, canonical module source path, `-std=`, `-fclang-compat=`,
/// resolved test flags (including `--target=`, `-stdlib=`, `-D`/`-U`,
/// warning flags, feature flags, include paths), preceding module
/// dependencies, BMI kind/image flags, written-refs verification, or object
/// emission produces a distinct key so tests can never observe another
/// test's build configuration.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StdModuleKey {
    /// Canonical path of the compiler executable.
    pub program: PathBuf,
    /// Compiler family (`Kiln`, `Clang`, ...).
    pub compiler_kind: CompilerKind,
    /// Canonical `KILN_LLVM_DIR` when `program` is kiln (`None` otherwise).
    pub llvm_dir: Option<PathBuf>,
    /// Logical module name (`"std"` or `"std.compat"`).
    pub module_name: String,
    /// Canonical path of the `.cppm` module source file.
    pub source_path: PathBuf,
    /// Language standard (`-std=<std>`).
    pub std: String,
    /// `-fclang-compat=<N>` level (kiln with a clang oracle).
    pub clang_compat: Option<u32>,
    /// Full resolved compiler flags (`args_for(program, spec)`), in order.
    pub args: Vec<String>,
    /// Resolved `(name, bmi_path)` of preceding module dependencies in order.
    pub deps: Vec<(String, PathBuf)>,
    /// `-fkiln-bmi-kind=<N>` (kiln only).
    pub bmi_kind: Option<u8>,
    /// `-fkiln-bmi-image` (kiln under test only).
    pub bmi_image: bool,
    /// `-fkiln-decl-extents` + `KILN_VERIFY_WRITTEN_REFS=1` (kiln only).
    pub verify_written_refs: bool,
    /// Whether an object file (`.o`) is built alongside the `.pcm`.
    pub need_object: bool,
}

/// Artifacts produced by one shared standard-module build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedStdModule {
    pub bmi: PathBuf,
    pub obj: Option<PathBuf>,
}

/// Cloneable failure of a shared standard-module build, propagated to every
/// test that requested the same key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CachedBuildError {
    Fail(String),
    Broken(String),
    Killed { mib: u64, details: String },
}

impl CachedBuildError {
    pub(super) fn from_problem(p: Problem) -> Self {
        match p {
            Problem::Fail(d) => Self::Fail(d),
            Problem::Broken(d) => Self::Broken(d),
            Problem::Killed { mib, details } => Self::Killed { mib, details },
        }
    }

    pub(super) fn into_problem(self) -> Problem {
        match self {
            Self::Fail(d) => Problem::Fail(d),
            Self::Broken(d) => Problem::Broken(d),
            Self::Killed { mib, details } => Problem::Killed { mib, details },
        }
    }

    fn is_host_error(&self) -> bool {
        match self {
            Self::Fail(msg) | Self::Broken(msg) => host_error::is_descriptor_shortage(msg),
            Self::Killed { .. } => false,
        }
    }
}

/// Single-flight state for one [`StdModuleKey`].
#[derive(Debug)]
struct Slot {
    id: usize,
    state: Mutex<SlotState>,
    ready: Condvar,
}

#[derive(Debug)]
enum SlotState {
    Empty,
    Building,
    Done(Result<CachedStdModule, CachedBuildError>),
}

/// Resets a slot from `Building` back to `Empty` and wakes waiting threads if
/// the builder unwinds before publishing a result.
struct ResetOnDrop<'a> {
    slot: &'a Slot,
    armed: bool,
}

impl Drop for ResetOnDrop<'_> {
    fn drop(&mut self) {
        if self.armed {
            let mut g = self.slot.state.lock().unwrap_or_else(PoisonError::into_inner);
            if matches!(*g, SlotState::Building) {
                *g = SlotState::Empty;
            }
            self.slot.ready.notify_all();
        }
    }
}

/// Per-run shared cache of prebuilt libc++ `std` and `std.compat` modules.
#[derive(Debug, Default)]
pub struct StdModuleCache {
    slots: Mutex<HashMap<StdModuleKey, Arc<Slot>>>,
}

impl StdModuleCache {
    /// Returns `(outcome, built_by_this_call)` for `key`.
    ///
    /// At most one thread executes `build(slot_id)` per key at a time. Other
    /// worker threads requesting the same key wait on that slot's condvar
    /// without holding the map lock or any jobserver token, while threads
    /// requesting different keys build concurrently.
    ///
    /// If `build` returns a transient host error (`EMFILE`/`ENFILE`) or
    /// panics, the slot returns to `Empty` and wakes waiting threads so
    /// retries do not observe a poisoned or stale failure.
    pub fn get_or_build<F>(
        &self,
        key: StdModuleKey,
        build: F,
    ) -> (Result<CachedStdModule, CachedBuildError>, bool)
    where
        F: FnOnce(usize) -> Result<CachedStdModule, CachedBuildError>,
    {
        let slot = {
            let mut map = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
            let next_id = map.len();
            Arc::clone(map.entry(key).or_insert_with(|| {
                Arc::new(Slot {
                    id: next_id,
                    state: Mutex::new(SlotState::Empty),
                    ready: Condvar::new(),
                })
            }))
        };

        let mut guard = slot.state.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            match &*guard {
                SlotState::Done(res) => return (res.clone(), false),
                SlotState::Building => {
                    guard = slot.ready.wait(guard).unwrap_or_else(PoisonError::into_inner);
                }
                SlotState::Empty => {
                    *guard = SlotState::Building;
                    break;
                }
            }
        }
        drop(guard);

        let mut reset = ResetOnDrop { slot: &slot, armed: true };
        let result = build(slot.id);
        let transient = result.as_ref().err().is_some_and(CachedBuildError::is_host_error);

        let mut guard = slot.state.lock().unwrap_or_else(PoisonError::into_inner);
        if transient {
            *guard = SlotState::Empty;
        } else {
            *guard = SlotState::Done(result.clone());
        }
        reset.armed = false;
        slot.ready.notify_all();
        drop(guard);

        (result, true)
    }

    /// Number of distinct keys currently tracked by the cache.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner).len()
    }
}

/// If `module:` unit `(name, resolved_src)` is libc++'s `std.cppm` or
/// `std.compat.cppm` from `libcxx_modules` and `spec` is eligible for the
/// shared prebuilt BMI cache, returns the canonical source path.
///
/// Eligibility requires:
/// - the test did not opt out via `//@ no-module-cache`,
/// - the test has no `header-unit:` lines (which would inject test-local
///   `-fmodule-file=` inputs into the module build), and
/// - the test has no per-test `mem<=N` budget (which could cause an OOM kill
///   under a lowered cap that does not apply to other tests).
pub(super) fn shared_std_module_source(
    spec: &TestSpec,
    name: &str,
    resolved_src: &Path,
    libcxx_modules: Option<&Path>,
) -> Option<PathBuf> {
    if spec.no_module_cache || !spec.header_units.is_empty() || spec.mem_mib.is_some() {
        return None;
    }
    let dir = libcxx_modules?;
    let expected = match name {
        "std" => "std.cppm",
        "std.compat" => "std.compat.cppm",
        _ => return None,
    };
    let canon_src = fs::canonicalize(resolved_src).ok()?;
    let canon_expected = fs::canonicalize(dir.join(expected)).ok()?;
    (canon_src == canon_expected).then_some(canon_src)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::*;

    fn base_key() -> StdModuleKey {
        StdModuleKey {
            program: PathBuf::from("/usr/bin/kiln++"),
            compiler_kind: CompilerKind::Kiln,
            llvm_dir: Some(PathBuf::from("/usr/lib/llvm-19")),
            module_name: "std".into(),
            source_path: PathBuf::from("/usr/lib/llvm-19/share/libc++/v1/std.cppm"),
            std: "c++20".into(),
            clang_compat: Some(19),
            args: vec!["-stdlib=libc++".into(), "-Wno-reserved-module-identifier".into()],
            deps: Vec::new(),
            bmi_kind: None,
            bmi_image: false,
            verify_written_refs: false,
            need_object: false,
        }
    }

    /// Every input that can affect the compiled BMI or object must yield a
    /// distinct cache key (zero cross-test state leakage).
    #[test]
    fn key_distinguishes_every_affecting_input() {
        let base = base_key();
        let variants = vec![
            base.clone(),
            StdModuleKey { program: PathBuf::from("/usr/bin/clang++-19"), ..base.clone() },
            StdModuleKey { compiler_kind: CompilerKind::Clang, ..base.clone() },
            StdModuleKey { llvm_dir: Some(PathBuf::from("/usr/lib/llvm-22")), ..base.clone() },
            StdModuleKey { llvm_dir: None, ..base.clone() },
            StdModuleKey { module_name: "std.compat".into(), ..base.clone() },
            StdModuleKey {
                source_path: PathBuf::from("/usr/lib/llvm-22/share/libc++/v1/std.cppm"),
                ..base.clone()
            },
            StdModuleKey { std: "c++23".into(), ..base.clone() },
            StdModuleKey { clang_compat: Some(22), ..base.clone() },
            StdModuleKey { clang_compat: None, ..base.clone() },
            // Target triple in args
            StdModuleKey {
                args: vec![
                    "--target=x86_64-linux-gnu".into(),
                    "-stdlib=libc++".into(),
                    "-Wno-reserved-module-identifier".into(),
                ],
                ..base.clone()
            },
            StdModuleKey {
                args: vec![
                    "--target=aarch64-linux-gnu".into(),
                    "-stdlib=libc++".into(),
                    "-Wno-reserved-module-identifier".into(),
                ],
                ..base.clone()
            },
            // Define / feature / warning flags in args
            StdModuleKey {
                args: vec![
                    "-stdlib=libc++".into(),
                    "-Wno-reserved-module-identifier".into(),
                    "-DFOO=1".into(),
                ],
                ..base.clone()
            },
            StdModuleKey {
                args: vec![
                    "-stdlib=libc++".into(),
                    "-Wno-reserved-module-identifier".into(),
                    "-fno-exceptions".into(),
                ],
                ..base.clone()
            },
            StdModuleKey {
                args: vec!["-stdlib=libstdc++".into(), "-Wno-reserved-module-identifier".into()],
                ..base.clone()
            },
            // Preceding module dependency
            StdModuleKey {
                deps: vec![("std".into(), PathBuf::from("/tmp/m0/std.pcm"))],
                ..base.clone()
            },
            // BMI kind / image / written-refs / object
            StdModuleKey { bmi_kind: Some(1), ..base.clone() },
            StdModuleKey { bmi_kind: Some(2), ..base.clone() },
            StdModuleKey { bmi_kind: Some(2), bmi_image: true, ..base.clone() },
            StdModuleKey { verify_written_refs: true, ..base.clone() },
            StdModuleKey { need_object: true, ..base.clone() },
        ];
        let unique: HashSet<StdModuleKey> = variants.iter().cloned().collect();
        assert_eq!(unique.len(), variants.len(), "every variant must have a unique key");
    }

    /// Multiple worker threads requesting the same unbuilt key concurrently
    /// must build it exactly once and all receive the identical artifact.
    #[test]
    fn concurrent_same_key_builds_once() {
        let cache = Arc::new(StdModuleCache::default());
        let builds = Arc::new(AtomicUsize::new(0));
        let workers = 8;
        let start = Arc::new(Barrier::new(workers));
        let key = base_key();

        let handles: Vec<_> = (0..workers)
            .map(|_| {
                let cache = Arc::clone(&cache);
                let builds = Arc::clone(&builds);
                let start = Arc::clone(&start);
                let key = key.clone();
                thread::spawn(move || {
                    start.wait();
                    cache.get_or_build(key, |slot_id| {
                        builds.fetch_add(1, Ordering::SeqCst);
                        thread::sleep(Duration::from_millis(25));
                        Ok(CachedStdModule {
                            bmi: PathBuf::from(format!("/scratch/m{slot_id}/std.pcm")),
                            obj: None,
                        })
                    })
                })
            })
            .collect();

        let mut built_count = 0;
        let mut results = Vec::new();
        for h in handles {
            let (res, built_here) = h.join().unwrap();
            if built_here {
                built_count += 1;
            }
            results.push(res.unwrap());
        }
        assert_eq!(builds.load(Ordering::SeqCst), 1);
        assert_eq!(built_count, 1);
        assert_eq!(cache.len(), 1);
        assert!(results.iter().all(|r| r == &results[0]));
    }

    /// Different keys must build concurrently (holding no global lock across
    /// builds), otherwise a barrier shared between two distinct builds would
    /// deadlock.
    #[test]
    fn concurrent_distinct_keys_do_not_serialize() {
        let cache = Arc::new(StdModuleCache::default());
        let in_build = Arc::new(Barrier::new(2));
        let k1 = base_key();
        let k2 = StdModuleKey { std: "c++23".into(), ..base_key() };

        let h1 = {
            let cache = Arc::clone(&cache);
            let in_build = Arc::clone(&in_build);
            thread::spawn(move || {
                cache.get_or_build(k1, |id| {
                    in_build.wait();
                    Ok(CachedStdModule { bmi: PathBuf::from(format!("m{id}.pcm")), obj: None })
                })
            })
        };
        let h2 = {
            let cache = Arc::clone(&cache);
            let in_build = Arc::clone(&in_build);
            thread::spawn(move || {
                cache.get_or_build(k2, |id| {
                    in_build.wait();
                    Ok(CachedStdModule { bmi: PathBuf::from(format!("m{id}.pcm")), obj: None })
                })
            })
        };

        let (r1, b1) = h1.join().unwrap();
        let (r2, b2) = h2.join().unwrap();
        assert!(b1 && b2);
        assert_ne!(r1.unwrap().bmi, r2.unwrap().bmi);
        assert_eq!(cache.len(), 2);
    }

    /// If a builder fails with a transient host error (EMFILE), the slot is
    /// not poisoned so a subsequent call retries and succeeds; if a builder
    /// panics, waiters are woken and can build cleanly.
    #[test]
    fn transient_host_error_and_panic_do_not_poison_cache() {
        let cache = Arc::new(StdModuleCache::default());
        let key = base_key();

        let (first, built1) = cache.get_or_build(key.clone(), |_| {
            Err(CachedBuildError::Fail("cannot spawn: Too many open files (os error 24)".into()))
        });
        assert!(built1 && first.is_err());

        let (second, built2) = cache.get_or_build(key, |id| {
            Ok(CachedStdModule { bmi: PathBuf::from(format!("m{id}/std.pcm")), obj: None })
        });
        assert!(built2);
        assert!(second.is_ok());

        // Panic recovery on another key.
        let key2 = StdModuleKey { std: "c++26".into(), ..base_key() };
        let cache2 = Arc::clone(&cache);
        let k2 = key2.clone();
        let panic_res =
            thread::spawn(move || cache2.get_or_build(k2, |_| panic!("simulated builder panic")))
                .join();
        assert!(panic_res.is_err());

        let (recovered, built3) = cache.get_or_build(key2, |id| {
            Ok(CachedStdModule { bmi: PathBuf::from(format!("m{id}/std.pcm")), obj: None })
        });
        assert!(built3 && recovered.is_ok());
    }

    /// Eligibility helper recognizes `std.cppm` and `std.compat.cppm` in
    /// `libcxx_modules` and respects `no-module-cache`, `header-unit:`, and
    /// `mem<=N`.
    #[test]
    fn eligibility_checks_source_and_opt_out() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("kiln-std-mod-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let std_cppm = dir.join("std.cppm");
        let compat_cppm = dir.join("std.compat.cppm");
        let other_cppm = dir.join("other.cppm");
        fs::write(&std_cppm, "export module std;\n").unwrap();
        fs::write(&compat_cppm, "export module std.compat;\n").unwrap();
        fs::write(&other_cppm, "export module other;\n").unwrap();

        let parse = |src: &str| {
            super::super::directives::parse(src, super::super::directives::Lang::Cxx).unwrap()
        };
        let plain = parse("//@ module: std=%{libcxx_modules}/std.cppm\n");
        let opt_out = parse("//@ module: std=%{libcxx_modules}/std.cppm\n//@ no-module-cache\n");
        let with_hu =
            parse("//@ header-unit: \"a.h\"\n//@ module: std=%{libcxx_modules}/std.cppm\n");
        let with_mem = parse("//@ mem<=512\n//@ module: std=%{libcxx_modules}/std.cppm\n");

        assert!(shared_std_module_source(&plain, "std", &std_cppm, Some(&dir)).is_some());
        assert!(shared_std_module_source(&plain, "std.compat", &compat_cppm, Some(&dir)).is_some());
        assert!(shared_std_module_source(&plain, "other", &other_cppm, Some(&dir)).is_none());
        assert!(shared_std_module_source(&plain, "std", &other_cppm, Some(&dir)).is_none());
        assert!(shared_std_module_source(&plain, "std", &std_cppm, None).is_none());
        assert!(shared_std_module_source(&opt_out, "std", &std_cppm, Some(&dir)).is_none());
        assert!(shared_std_module_source(&with_hu, "std", &std_cppm, Some(&dir)).is_none());
        assert!(shared_std_module_source(&with_mem, "std", &std_cppm, Some(&dir)).is_none());

        let _ = fs::remove_dir_all(&dir);
    }
}
