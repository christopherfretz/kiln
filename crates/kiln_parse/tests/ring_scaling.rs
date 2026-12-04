//! Forward-declared `constexpr` global rings whose closing initializer runs a
//! global-address-loading loop, followed by NTTP instantiation (WP-4294).

use std::fmt::Write as _;
use std::sync::Arc;

use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

fn ring_source(n: usize, iters: usize) -> String {
    let mut src = String::with_capacity(n * 64 + 512);
    src.push_str("struct N { const N *next; int v; };\n");
    src.push_str("template <const N &> struct A { static constexpr int ok = 1; };\n");
    for i in 0..n {
        let _ = writeln!(src, "extern const N m{i};");
    }
    let _ = writeln!(
        src,
        "constexpr int spin(const N *p) {{\n\
         \tint acc = 0;\n\
         \tfor (int i = 0; i < {iters}; ++i) acc += (&m0 == p) ? 1 : 0;\n\
         \treturn acc;\n\
         }}"
    );
    for i in 0..n - 1 {
        let next = i + 1;
        let _ = writeln!(src, "constexpr N m{i}{{&m{next}, {i}}};");
    }
    let _ = writeln!(src, "constexpr N m{}{{&m0, spin(m0.next) + m0.v}};", n - 1);
    let _ =
        writeln!(src, "static_assert(m{}.next == &m0 && m0.next == &m1 && A<m0>::ok == 1);", n - 1);
    src
}

fn compile_ring(src: &str, steps: u64) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("ring.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let dopts = DiagOptions::default();
    let engine = DiagEngine::new(&sm, &dopts, sink.clone());
    let mut limits = ConstexprLimits::default();
    limits.budget.steps = steps;
    let _ = parse_tu(
        &sm,
        &interner,
        file,
        &engine,
        Target::for_arch(Arch::X86_64),
        &ParseOptions::default(),
        limits,
    );
    let errs = sink.take();
    assert!(errs.is_empty(), "unexpected diagnostics: {errs:?}");
}

/// Evaluates a 500-node ring whose closing initializer runs a 20k-iteration
/// global-address loop and verifies subsequent `A<m0>` NTTP instantiation.
#[test]
fn ring_bound_tainted_nttp_ok() {
    let src = ring_source(500, 20_000);
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || compile_ring(&src, 1_048_576))
        .expect("spawn")
        .join()
        .expect("parse thread");
}

/// Benchmark reproducing the 20,000-node ring with a 2,000,000-iteration loop
/// in the closing initializer (`cargo test --release -p kiln_parse --test
/// ring_scaling -- --ignored --nocapture`).
#[test]
#[ignore = "benchmark"]
fn bench_ring_20k_bound_tainted() {
    let src = ring_source(20_000, 2_000_000);
    let t0 = std::time::Instant::now();
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || compile_ring(&src, 16_000_000))
        .expect("spawn")
        .join()
        .expect("parse thread");
    let elapsed = t0.elapsed();
    println!("bench ring_20k_bound_tainted(2M): elapsed={elapsed:?}");
}
