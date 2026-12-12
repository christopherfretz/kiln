//! The odr-use probe table (WP-5133, spec/ast.md §29.6.9): every annotated
//! entity of `odr_uses/probes.cpp` against the standard's answer, at
//! `-fclang-compat=19` and `22`. No row may be an under-approximation
//! (`NotUsed` for an odr-used entity), and each row must answer as its tag
//! says.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;

use kiln_ast::dump::AstNames;
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::Std;
use kiln_parse::{OdrUnknown, OdrUse, OdrUseKind, OdrUseState, ParseOptions, parse_file};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

const SOURCE: &str = include_str!("odr_uses/probes.cpp");

/// The design's group sizes (docs/design/wp-5133-odr-use-contract.md §4).
const GROUPS: &[(&str, usize)] = &[
    ("variables", 36),
    ("functions", 62),
    ("implicit", 75),
    ("coroutines", 16),
    ("templated", 21),
    ("instantiated", 54),
    ("recursion", 9),
];

/// The totals at compat 22: exact, over-approximate, unknown.
const EXPECTED: [usize; 3] = [268, 4, 1];

/// One annotated row: its group, tag and the entity's key (as the dump
/// prints it, escapes included).
struct Row<'a> {
    group: &'a str,
    tag: &'a str,
    key: String,
}

fn rows() -> Vec<Row<'static>> {
    let mut out = Vec::new();
    let mut group = "";
    for (i, line) in SOURCE.lines().enumerate() {
        if let Some(g) = line.strip_prefix("//# group ") {
            group = g.trim();
            continue;
        }
        let mut rest = line;
        while let Some(k) = rest.find(" @") {
            rest = &rest[k + 2..];
            let Some((tag, after)) = rest.split_once(" \"") else { break };
            if !matches!(tag, "Y" | "N" | "N+" | "Y?") {
                continue;
            }
            let mut end = 0;
            let bytes = after.as_bytes();
            while end < bytes.len() && bytes[end] != b'"' {
                end += if bytes[end] == b'\\' { 2 } else { 1 };
            }
            let key = after[..end].replace("@LINE", &(i + 1).to_string());
            out.push(Row { group, tag, key });
            rest = &after[end..];
        }
    }
    out
}

/// The dump's state per key (`odr-use <state> <kinds> "<key>" ...`).
fn answers(dump: &str) -> BTreeMap<String, (String, String)> {
    let mut out = BTreeMap::new();
    for line in dump.lines() {
        let Some(rest) = line.strip_prefix("odr-use ") else { continue };
        let Some((state, rest)) = rest.split_once(' ') else { continue };
        let Some((kinds, rest)) = rest.split_once(" \"") else { continue };
        let bytes = rest.as_bytes();
        let mut end = 0;
        while end < bytes.len() && bytes[end] != b'"' {
            end += if bytes[end] == b'\\' { 2 } else { 1 };
        }
        out.insert(rest[..end].to_owned(), (state.to_owned(), kinds.to_owned()));
    }
    out
}

/// Parses `src` at `version`, recording when `record`; returns the
/// answer per entity key and the error count.
fn parse_at(
    src: &str,
    version: u32,
    record: bool,
) -> (BTreeMap<String, Option<OdrUse>>, String, usize) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("probes.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let dopts = DiagOptions { clang_compat: version, ..DiagOptions::default() };
    let engine = DiagEngine::new(&sm, &dopts, sink.clone());
    let opts = ParseOptions {
        clang_compat: version,
        std: Std::Cxx20,
        odr_uses: record,
        ..ParseOptions::default()
    };
    let ast = parse_file(&sm, &interner, file, &engine, Target::for_arch(Arch::X86_64), &opts);
    let errors =
        sink.take().into_iter().filter(|d| matches!(d.level, Level::Error | Level::Fatal)).count();
    let names = AstNames::for_keys(&ast, &sm);
    let mut by_key = BTreeMap::new();
    for d in ast.decls.ids() {
        if ast.first(d) == d {
            // A template and its pattern share a key: keep the entity.
            let slot = by_key.entry(names.decl_key(d)).or_insert(None);
            if slot.is_none() {
                *slot = ast.odr_use(d);
            }
        }
    }
    (by_key, kiln_ast::odr_uses::dump(&ast, &sm, Some(file)), errors)
}

fn dump_at(version: u32) -> String {
    let (_, dump, errors) = parse_at(SOURCE, version, true);
    assert_eq!(errors, 0, "kiln {version}: the probes have errors");
    dump
}

fn state(answers: &BTreeMap<String, Option<OdrUse>>, key: &str) -> Option<OdrUseState> {
    answers.get(key).unwrap_or_else(|| panic!("no entity {key}")).map(|a| a.state)
}

/// The fail-closed rule (spec/ast.md §29.6.6) at the query: recording off
/// answers `Unknown(not-recorded)` for every entity, a unit with errors
/// answers `Unknown(invalid-unit)` for an entity without a record, and a
/// declaration that is no entity answers `None`.
#[test]
fn fail_closed_answers() {
    let src = "void used(); void unused(); struct S { int field; };\n\
               void user() { used(); }\n";
    for version in [19, 22] {
        let (on, _, errors) = parse_at(src, version, true);
        assert_eq!(errors, 0);
        assert_eq!(state(&on, "used()"), Some(OdrUseState::Used));
        assert_eq!(state(&on, "unused()"), Some(OdrUseState::NotUsed));
        assert_eq!(state(&on, "S::field"), None, "a non-static data member is no entity");
        let w = on["used()"].and_then(|a| a.witness).expect("a witness");
        assert_eq!(w.kind, OdrUseKind::Named);
        let (off, _, _) = parse_at(src, version, false);
        for key in ["used()", "unused()", "user()"] {
            assert_eq!(
                state(&off, key),
                Some(OdrUseState::Unknown(OdrUnknown::NotRecorded)),
                "{key} with recording off"
            );
        }
        let bad = format!("{src}int broken = undeclared_name;\n");
        let (inv, _, errors) = parse_at(&bad, version, true);
        assert!(errors > 0);
        assert_eq!(state(&inv, "used()"), Some(OdrUseState::Used), "a record still answers");
        assert_eq!(state(&inv, "unused()"), Some(OdrUseState::Unknown(OdrUnknown::InvalidUnit)));
    }
}

#[test]
fn probe_table_has_no_under_approximation() {
    let rows = rows();
    let mut sizes: BTreeMap<&str, usize> = BTreeMap::new();
    for r in &rows {
        *sizes.entry(r.group).or_default() += 1;
    }
    for &(g, n) in GROUPS {
        assert_eq!(sizes.get(g).copied().unwrap_or(0), n, "rows in group {g}");
    }
    assert_eq!(rows.len(), 273);
    let mut problems = Vec::new();
    let mut table = String::new();
    for version in [19, 22] {
        let dump = dump_at(version);
        let got = answers(&dump);
        // Per group: exact, over-approximate, unknown.
        let mut counts: BTreeMap<&str, [usize; 3]> = BTreeMap::new();
        for r in &rows {
            let Some((state, kinds)) = got.get(&r.key) else {
                problems.push(format!("kiln {version}: no entity \"{}\"", r.key));
                continue;
            };
            let c = counts.entry(r.group).or_default();
            let std_used = matches!(r.tag, "Y" | "Y?");
            let used = state == "used";
            let unknown = state.starts_with("unknown");
            if std_used && !used && !unknown {
                problems.push(format!(
                    "kiln {version}: UNDER-APPROXIMATION \"{}\": {state} {kinds}",
                    r.key
                ));
                continue;
            }
            let want_ok = match r.tag {
                "Y" => used,
                "N" => state == "not-used",
                "N+" => used || unknown,
                "Y?" => unknown,
                _ => false,
            };
            if !want_ok {
                problems.push(format!(
                    "kiln {version}: \"{}\" tagged {} answers {state} {kinds}",
                    r.key, r.tag
                ));
            }
            if unknown {
                c[2] += 1;
            } else if used == std_used {
                c[0] += 1;
            } else {
                c[1] += 1;
            }
        }
        if version == 22 {
            let mut all = [0; 3];
            for &(g, n) in GROUPS {
                let c = counts.get(g).copied().unwrap_or_default();
                let _ = writeln!(
                    table,
                    "{g:<14} {n:>3} rows: {:>3} exact, {:>2} over, {:>2} unknown",
                    c[0], c[1], c[2]
                );
                for (a, x) in all.iter_mut().zip(c) {
                    *a += x;
                }
            }
            let _ = writeln!(
                table,
                "{:<14} {:>3} rows: {:>3} exact, {:>2} over, {:>2} unknown",
                "all",
                rows.len(),
                all[0],
                all[1],
                all[2]
            );
            // The design's numbers (§4): 263 exact, 4 over and 1 unknown
            // with the full plan, none under; the five templated-entity
            // rows of the review's D3 roll-up are exact too.
            assert_eq!(all, EXPECTED, "exact, over, unknown at compat 22\n{table}");
        }
    }
    eprint!("{table}");
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

/// The messages of the `drv_verify_odr_uses` errors of `src` parsed at
/// `version` with `KILN_VERIFY_ODR_USES` (`ParseOptions::verify_odr_uses`,
/// spec/ast.md §29.6.10), and the count of the other errors.
fn verify_faults(src: &str, version: u32) -> (Vec<String>, usize) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("verify.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let dopts = DiagOptions { clang_compat: version, ..DiagOptions::default() };
    let engine = DiagEngine::new(&sm, &dopts, sink.clone());
    let opts = ParseOptions {
        clang_compat: version,
        std: Std::Cxx20,
        verify_odr_uses: true,
        ..ParseOptions::default()
    };
    let _ast = parse_file(&sm, &interner, file, &engine, Target::for_arch(Arch::X86_64), &opts);
    let (faults, others): (Vec<_>, Vec<_>) = sink
        .take()
        .into_iter()
        .filter(|d| matches!(d.level, Level::Error | Level::Fatal))
        .partition(|d| d.id == Some(kiln_diag::DiagId::drv_verify_odr_uses));
    (faults.into_iter().map(|d| d.message).collect(), others.len())
}

/// V1 is clean on the probe table: every entity a definition of the
/// probes odr-uses answers `Used` or `Unknown`.
#[test]
fn verify_is_clean_on_the_probes() {
    for version in [19, 22] {
        let (faults, errors) = verify_faults(SOURCE, version);
        assert_eq!(errors, 0, "kiln {version}: the probes have errors");
        assert!(faults.is_empty(), "kiln {version}:\n{}", faults.join("\n"));
    }
}

/// V1 skips the definition of an implicitly defined function that
/// answers `NotUsed`: sema defines the conversion function of a lambda in
/// a default argument no call uses (or in a default member initializer
/// no initialization consumes), and the `__invoke` it names answers
/// `NotUsed` too.
#[test]
fn verify_skips_an_unused_implicit_definition() {
    let src = "void m(int (*p)() = [] { return 1; });\n\
               struct M { int (*fp)(int) = [](int a) { return a - 1; }; };\n";
    for version in [19, 22] {
        let (faults, errors) = verify_faults(src, version);
        assert_eq!((faults.len(), errors), (0, 0), "kiln {version}: {faults:?}");
    }
}

/// The verifier fails on a missed mark: the test-only mutation
/// (`odr-verify-mutation`) drops every record of `odr_verify_dropped_mark`,
/// and V1 reports each definition's use of it, with the node and the
/// holder; the same unit without the mutated name is clean.
#[test]
fn verify_reports_a_dropped_mark() {
    let src = "int odr_verify_dropped_mark();\n\
               struct S { S(); };\n\
               int caller() { S s; return odr_verify_dropped_mark(); }\n\
               int (*const ptr)() = &odr_verify_dropped_mark;\n";
    for version in [19, 22] {
        let (faults, errors) = verify_faults(src, version);
        assert_eq!(errors, 0);
        assert_eq!(faults.len(), 1, "kiln {version}: one fault per entity:\n{}", faults.join("\n"));
        assert!(
            faults[0].starts_with(
                "kiln internal check failed (odr-use records): V1: \"odr_verify_dropped_mark()\" (named) in the definition of \"caller()\""
            ),
            "kiln {version}: {}",
            faults[0]
        );
        let clean = src.replace("odr_verify_dropped_mark", "kept_mark");
        let (faults, errors) = verify_faults(&clean, version);
        assert_eq!((faults.len(), errors), (0, 0), "kiln {version}: {faults:?}");
    }
}

/// The answer for `key` in `src` at `version` (the unit must parse
/// without errors).
fn answer_of(src: &str, version: u32, key: &str) -> OdrUse {
    let (by_key, _, errors) = parse_at(src, version, true);
    assert_eq!(errors, 0, "kiln {version}: errors in\n{src}");
    by_key
        .get(key)
        .unwrap_or_else(|| panic!("kiln {version}: no entity {key}"))
        .unwrap_or_else(|| panic!("kiln {version}: {key} is no entity"))
}

fn assert_used_with(src: &str, keys: &[&str], kind: OdrUseKind) {
    for version in [19, 22] {
        for key in keys {
            let a = answer_of(src, version, key);
            assert_eq!(a.state, OdrUseState::Used, "kiln {version}: {key}: {a:?}");
            assert!(a.kinds.contains(kind), "kiln {version}: {key} lacks {kind:?}: {a:?}");
        }
    }
}

/// A D3 witness on a specialization rolls up to the templated entity the
/// source wrote, as D1 and D2 do (spec/ast.md §29.6.5).
#[test]
fn d3_rolls_up_to_the_template() {
    let src = "template<class T> void clean(int*) {}\n\
               template<class U> void f() { int c __attribute__((cleanup(clean<int>))) = 0; (void)c; }\n\
               void u() { f<char>(); }\n\
               template<class T> T vt{};\n\
               template<int*> struct X {};\n\
               template<class U> void g() { X<&vt<int>> x; (void)x; }\n\
               void u2() { g<char>(); }\n\
               template<class T> struct Q { static int s; };\n\
               template<class T> int Q<T>::s;\n\
               template<class U> void h() { X<&Q<int>::s> x; (void)x; }\n\
               void u3() { h<char>(); }\n";
    assert_used_with(src, &["clean(int *)", "vt", "Q::s"], OdrUseKind::ViaSpecialization);
}

/// The call operator of a closure an instantiation rebuilt rolls up to
/// the pattern closure's (spec/ast.md §29.6.5).
#[test]
fn closure_members_roll_up() {
    let src = "template<class T> int g() { auto l = [] { return 1; }; return l(); }\n\
               int ug = g<int>();\n\
               template<class T> struct S { int m() { return []{ return 1; }(); } };\n\
               int us = S<int>().m();\n";
    for version in [19, 22] {
        let (by_key, _, errors) = parse_at(src, version, true);
        assert_eq!(errors, 0);
        let mut seen = 0;
        for prefix in ["g()::(lambda", "S::m()::(lambda"] {
            for (key, a) in &by_key {
                if key.starts_with(prefix) && key.ends_with("::operator()() const") {
                    let a = a.expect("an entity");
                    assert_eq!(a.state, OdrUseState::Used, "kiln {version}: {key}: {a:?}");
                    assert!(a.kinds.contains(OdrUseKind::ViaSpecialization), "{key}: {a:?}");
                    seen += 1;
                }
            }
        }
        assert_eq!(seen, 2, "kiln {version}: the two pattern call operators");
    }
}

/// A block-scope variable of a function that is not a template, named
/// in a D3 position of a generic lambda in it, has its own answer: the
/// call operator template was instantiated, so the witness is held.
#[test]
fn d3_witness_of_a_local_of_a_non_template() {
    let src = "template<int*> struct X {};\n\
               void f() { static int s; auto l = [](auto) { X<&s> x; (void)x; }; l(1); }\n\
               void g() { static int t; auto l = [](auto) { int a[&t != nullptr ? 2 : 1]; (void)a; }; l(1); }\n\
               void h() { static int w; auto l = [](auto) { return &w; }; l(1); }\n";
    assert_used_with(src, &["f()::s", "g()::t"], OdrUseKind::PatternInstantiated);
    assert_used_with(src, &["h()::w"], OdrUseKind::Named);
}

/// Uses sema builds and the source does not write are `Implicit`
/// (spec/ast.md §29.6.4).
#[test]
fn protocol_uses_are_implicit() {
    let src = "struct S { operator bool() const; };\n\
               bool b(S s) { return !s; }\n\
               struct C { operator bool() const; };\n\
               void c(C x) { if (x) {} }\n\
               struct F { using P = void (*)(int); operator P() const; };\n\
               void sur(F f) { f(1); }\n\
               struct R { int *begin(); int *end(); };\n\
               namespace q { struct Q {}; int *begin(Q &); int *end(Q &); }\n\
               unsigned long long operator\"\"_k(unsigned long long v);\n\
               void r(R &rr, q::Q &qq) { for (int i : rr) (void)i; for (int i : qq) (void)i; (void)3_k; }\n";
    let keys = [
        "S::operator bool() const",
        "C::operator bool() const",
        "F::operator void (*)(int)() const",
        "R::begin()",
        "R::end()",
        "q::begin(q::Q &)",
        "q::end(q::Q &)",
        "operator\"\"_k(unsigned long long)",
    ];
    for version in [19, 22] {
        for key in keys {
            let a = answer_of(src, version, key);
            assert_eq!(a.state, OdrUseState::Used, "kiln {version}: {key}: {a:?}");
            assert_eq!(a.witness.map(|w| w.kind), Some(OdrUseKind::Implicit), "{key}: {a:?}");
            assert!(!a.kinds.contains(OdrUseKind::Named), "kiln {version}: {key}: {a:?}");
        }
        let n = answer_of(src, version, "b(S)");
        assert_eq!(n.state, OdrUseState::NotUsed);
    }
}

/// D2's witness is a constructor definition of the class or of a class
/// derived from it, not the first of the unit (spec/ast.md §29.6.5).
#[test]
fn d2_witness_is_per_class() {
    let src = "typedef decltype(sizeof 0) size_t;\n\
               struct C { int x; static void* operator new(size_t); };\n\
               void use() { C c; }\n\
               struct E { int x; static void* operator new(size_t); };\n\
               void use2(E* p) { E e = *p; (void)e; }\n";
    for version in [19, 22] {
        for (key, line) in
            [("C::operator new(unsigned long)", 2), ("E::operator new(unsigned long)", 4)]
        {
            let (_, dump, errors) = parse_at(src, version, true);
            assert_eq!(errors, 0);
            let row = dump
                .lines()
                .find(|l| l.contains(&format!("\"{key}\"")))
                .unwrap_or_else(|| panic!("no row for {key}\n{dump}"));
            assert!(
                row.contains("used class-allocation") && row.contains(&format!("witness {line}:")),
                "kiln {version}: {row}"
            );
        }
    }
}

/// The destructor of a member, used at the end of a user-defined
/// destructor, is held by that destructor (spec/ast.md §29.6.3).
#[test]
fn subobject_destructors_are_held_by_the_destructor() {
    let src = "struct M { ~M(); };\nstruct A1 { M m; ~A1() {} };\n";
    for version in [19, 22] {
        let (by_key, _, errors) = parse_at(src, version, true);
        assert_eq!(errors, 0);
        let a = by_key["M::~M()"].expect("an entity");
        assert_eq!(a.state, OdrUseState::Used, "kiln {version}: {a:?}");
        let (_, dump, _) = parse_at(src, version, true);
        let row = dump.lines().find(|l| l.contains("\"M::~M()\"")).expect("a row");
        assert!(row.ends_with("in \"A1::~A1()\""), "kiln {version}: {row}");
    }
}
