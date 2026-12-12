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

/// The design's group sizes (docs/design/wp-5133-odr-use-contract.md §4),
/// grown by the rows of later reviews (closure members, the statics of
/// templated functions, and a block-scope `extern`, a `cleanup` function
/// and a static data member named by a class member access in
/// `templated`).
const GROUPS: &[(&str, usize)] = &[
    ("variables", 36),
    ("functions", 62),
    ("implicit", 75),
    ("coroutines", 16),
    ("templated", 70),
    ("instantiated", 54),
    ("recursion", 9),
];

/// The totals at compat 22: exact, over-approximate, unknown.
const EXPECTED: [usize; 3] = [316, 5, 1];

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
            let key = after[..end]
                .replace("@LINE", &(i + 1).to_string())
                .replace("@PREV", &i.to_string());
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
    parse_std(src, version, record, Std::Cxx20)
}

/// [`parse_at`] at language standard `std`.
fn parse_std(
    src: &str,
    version: u32,
    record: bool,
    std: Std,
) -> (BTreeMap<String, Option<OdrUse>>, String, usize) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("probes.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let dopts = DiagOptions { clang_compat: version, ..DiagOptions::default() };
    let engine = DiagEngine::new(&sm, &dopts, sink.clone());
    let opts =
        ParseOptions { clang_compat: version, std, odr_uses: record, ..ParseOptions::default() };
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
    assert_eq!(rows.len(), 322);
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
            // of its 268 rows with the full plan, none under. Of the rows
            // added since, one is `N+` (spec/ast.md §29.6.7).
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

/// A D3 position in the body of a lambda that is not generic, written
/// outside any function body of a template (a variable template's
/// initializer, a static data member's, a default argument, a default
/// member initializer, a default template argument), in a lambda nested
/// in one, or in a local class in one: the call operator is instantiated
/// with the enclosing initializer, not as a function definition, so the
/// witness has no unit and is used with `PatternUnheld` (spec/ast.md
/// §29.6.5). The same positions in a generic lambda, a lambda in a
/// function body, a member template, an out-of-line member, an explicit
/// instantiation and a virtual member have an instantiated unit.
#[test]
fn d3_lambda_outside_a_function_body_has_no_unit() {
    let body = |n: u32| {
        format!(
            "int a[b{n}()]; TA<t{n}()> x; TP<&gv{n}> y; int c __attribute__((cleanup(c{n}))) = 0; \
             (void)a; (void)x; (void)y; (void)c;"
        )
    };
    let mut src = String::from("template <int N> struct TA {};\ntemplate <int *P> struct TP {};\n");
    for n in 1..=15 {
        writeln!(
            src,
            "constexpr int b{n}() {{ return 1; }} constexpr int t{n}() {{ return 1; }} int gv{n}; void c{n}(int *);"
        )
        .unwrap();
    }
    let shapes = [
        format!(
            "template <class T> auto v1 = [] {{ {} return 0; }};\nint u1() {{ return v1<int>(); }}\n",
            body(1)
        ),
        format!(
            "template <class T> struct S2 {{ static inline auto l = [] {{ {} return 0; }}; }};\nint u2() {{ return S2<int>::l(); }}\n",
            body(2)
        ),
        format!(
            "template <class T> int f3(int (*p)() = [] {{ {} return 0; }}) {{ return p(); }}\nint u3() {{ return f3<int>(); }}\n",
            body(3)
        ),
        format!(
            "template <class T> struct S4 {{ int (*p)() = [] {{ {} return 0; }}; }};\nint u4() {{ return S4<int>{{}}.p(); }}\n",
            body(4)
        ),
        format!(
            "template <class T, auto F = [] {{ {} return 0; }}> int f5() {{ return F(); }}\nint u5() {{ return f5<int>(); }}\n",
            body(5)
        ),
        format!(
            "template <class T> auto v6 = [] {{ return [] {{ {} return 0; }}(); }};\nint u6() {{ return v6<int>(); }}\n",
            body(6)
        ),
        format!(
            "template <class T> auto v7 = [] {{ struct L {{ static int g() {{ {} return 0; }} }}; return L::g(); }};\nint u7() {{ return v7<int>(); }}\n",
            body(7)
        ),
    ];
    let controls = [
        format!(
            "template <class T> auto g8 = [](auto) {{ {} return 0; }};\nint u8() {{ return g8<int>(0); }}\n",
            body(8)
        ),
        format!(
            "template <class T> struct S9 {{ static inline auto l = [](auto) {{ {} return 0; }}; }};\nint u9() {{ return S9<int>::l(0); }}\n",
            body(9)
        ),
        format!(
            "template <class T> int f10() {{ return [] {{ {} return 0; }}(); }}\nint u10() {{ return f10<int>(); }}\n",
            body(10)
        ),
        format!(
            "struct S11 {{ template <class T> int m() {{ {} return 0; }} }};\nint u11() {{ return S11{{}}.m<int>(); }}\n",
            body(11)
        ),
        format!(
            "template <class T> struct S12 {{ int m(); }};\ntemplate <class T> int S12<T>::m() {{ {} return 0; }}\nint u12() {{ return S12<int>{{}}.m(); }}\n",
            body(12)
        ),
        format!(
            "template <class T> int f13() {{ {} return 0; }}\ntemplate int f13<int>();\n",
            body(13)
        ),
        format!(
            "template <class T> struct S14 {{ virtual int m() {{ {} return 0; }} }};\nS14<int> s14;\n",
            body(14)
        ),
        format!(
            "template <class T> int f15(int (*p)(int) = [](auto) {{ {} return 0; }}) {{ return p(0); }}\nint u15() {{ return f15<int>(); }}\n",
            body(15)
        ),
    ];
    for s in shapes.iter().chain(&controls) {
        src += s;
    }
    let keys = |ns: std::ops::RangeInclusive<u32>| {
        ns.flat_map(|n| {
            [format!("b{n}()"), format!("t{n}()"), format!("gv{n}"), format!("c{n}(int *)")]
        })
        .collect::<Vec<_>>()
    };
    let unheld = keys(1..=7);
    let held = keys(8..=15);
    let unheld: Vec<&str> = unheld.iter().map(String::as_str).collect();
    let held: Vec<&str> = held.iter().map(String::as_str).collect();
    assert_used_with(&src, &unheld, OdrUseKind::PatternUnheld);
    assert_used_with(&src, &held, OdrUseKind::PatternInstantiated);
}

/// V1 sees the positions an instantiation keeps from the template
/// definition (D3): the test-only mutation drops the instantiated unit of
/// `odr_verify_dropped_unit`, so its pattern witnesses give nothing, and
/// V1 reports what the instantiation's block-scope declarations keep: an
/// array bound, a template argument of a local's type, `TP<&gv>`. The
/// same unit without the mutated name is clean.
#[test]
fn verify_reports_a_dropped_instantiated_unit() {
    let src = "int dg;\n\
               constexpr int db() { return 1; }\n\
               constexpr int dt() { return 1; }\n\
               template <int N> struct TA {};\n\
               template <int *P> struct TP {};\n\
               template <class T> int odr_verify_dropped_unit() {\n\
               \x20 int a[db()]; TA<dt()> x; TP<&dg> y; (void)a; (void)x; (void)y; return 0;\n\
               }\n\
               int caller() { return odr_verify_dropped_unit<int>(); }\n";
    for version in [19, 22] {
        let (faults, errors) = verify_faults(src, version);
        assert_eq!(errors, 0);
        let all = faults.join("\n");
        for want in [
            "V1: \"dg\" (named) in the definition of \"odr_verify_dropped_unit<int>()\"",
            "V1: \"db()\" (named) in the definition of \"odr_verify_dropped_unit<int>()\"",
            "V1: \"dt()\" (named) in the definition of \"odr_verify_dropped_unit<int>()\"",
        ] {
            assert!(all.contains(want), "kiln {version}: no {want}:\n{all}");
        }
        let clean = src.replace("odr_verify_dropped_unit", "kept_unit");
        let (faults, errors) = verify_faults(&clean, version);
        assert_eq!((faults.len(), errors), (0, 0), "kiln {version}: {faults:?}");
    }
}

/// V1 checks that each block-scope declaration of a new entity an
/// instantiation made is linked to the declaration it was declared from:
/// the test-only mutation drops the declared-from edge of the locals
/// named `odr_verify_dropped_edge`.
#[test]
fn verify_reports_a_dropped_declared_from_edge() {
    let src = "template <class T> int f() { static int odr_verify_dropped_edge = 1; return odr_verify_dropped_edge; }\n\
               int u = f<int>();\n\
               template <class T> int g() { int odr_verify_dropped_edge = 2; return odr_verify_dropped_edge; }\n\
               int w = g<int>();\n";
    for version in [19, 22] {
        let (faults, errors) = verify_faults(src, version);
        assert_eq!(errors, 0);
        assert_eq!(faults.len(), 2, "kiln {version}:\n{}", faults.join("\n"));
        for (f, holder) in faults.iter().zip(["f<int>()", "g<int>()"]) {
            let want = format!(
                "V1: \"{holder}::odr_verify_dropped_edge\" (declared by an instantiation) in the definition of \"{holder}\" has no declared-from edge"
            );
            assert!(f.contains(&want), "kiln {version}: {f}");
        }
        let clean = src.replace("odr_verify_dropped_edge", "kept_edge");
        let (faults, errors) = verify_faults(&clean, version);
        assert_eq!((faults.len(), errors), (0, 0), "kiln {version}: {faults:?}");
    }
}

/// The body of an explicit specialization is written, not made by an
/// instantiation: its block-scope declarations need no declared-from edge
/// (a member of a class template specialization, a member template's, a
/// function template's, a local class's member and a lambda in one, as
/// in libstdc++'s `_Sp_counted_base<_S_atomic>::_M_release()`); nor
/// does a function a class template befriends and the namespace defines.
#[test]
fn verify_skips_explicit_specializations() {
    let src = "template <class T> struct B { int r(); };\n\
               template <> inline int B<int>::r() { int x = 1; static int y = 2; return x + y; }\n\
               int u1 = B<int>().r();\n\
               template <class T> struct C { template <class U> int m(); };\n\
               template <> template <> int C<int>::m<int>() { int x = 3; return x; }\n\
               int u2 = C<int>().m<int>();\n\
               template <class T> int g();\n\
               template <> int g<int>() { int x = 4; return x; }\n\
               int u3 = g<int>();\n\
               template <class T> struct D { int r(); };\n\
               template <> int D<int>::r() {\n\
                 struct L { int f() { int x = 5; return x; } };\n\
                 return L().f() + [] { int y = 6; return y; }();\n\
               }\n\
               int u4 = D<int>().r();\n\
               int fr();\n\
               template <class T> struct F { friend int fr(); };\n\
               F<int> f5;\n\
               int fr() { int x = 7; return x; }\n";
    for version in [19, 22] {
        let (faults, errors) = verify_faults(src, version);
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

/// Every member of a closure an instantiation rebuilt rolls up to the
/// pattern closure's member with the same role (spec/ast.md §29.6.5): the
/// call operator, the conversion function to pointer to function, the
/// invoker, and a generic lambda's conversion and invoker templates.
#[test]
fn closure_members_roll_up() {
    let src = "template<class T> int g() { auto l = [] { return 1; }; return l(); }\n\
               int ug = g<int>();\n\
               template<class T> struct S { int m() { return []{ return 1; }(); } };\n\
               int us = S<int>().m();\n\
               template<class T> int c() { auto l = [] { return 1; }; int (*fp)() = l; return fp(); }\n\
               int uc = c<int>();\n\
               template<class T> int ga() { auto l = [](auto x) { return x; }; int (*fp)(int) = l; return fp(1); }\n\
               int uga = ga<int>();\n\
               template<class T> int gp() { auto l = [] { return 4; }; return (+l)(); }\n\
               int ugp = gp<int>();\n\
               template<class T> int gn() { auto o = [] { return 1; }; return o(); }\n\
               int ugn = gn<int>();\n";
    // (prefix, suffix, standard answer)
    let want = [
        ("g()::(lambda", "::operator()() const", true),
        ("S::m()::(lambda", "::operator()() const", true),
        ("c()::(lambda", "::operator auto (*)()() const", true),
        ("c()::(lambda", "::__invoke()", true),
        ("ga()::(lambda", "::operator auto (*)(type-parameter-1-0)() const", true),
        ("ga()::(lambda", "::__invoke(type-parameter-1-0)", true),
        ("ga<int>()::(lambda", "::operator auto (*)(type-parameter-0-0)() const", true),
        ("ga<int>()::(lambda", "::__invoke(type-parameter-0-0)", true),
        ("gp()::(lambda", "::operator auto (*)()() const", true),
        ("gp()::(lambda", "::__invoke()", true),
        ("gn()::(lambda", "::operator auto (*)()() const", false),
        ("gn()::(lambda", "::__invoke()", false),
    ];
    for version in [19, 22] {
        let (by_key, _, errors) = parse_at(src, version, true);
        assert_eq!(errors, 0);
        for (prefix, suffix, used) in want {
            let hits: Vec<_> = by_key
                .iter()
                .filter(|(k, _)| k.starts_with(prefix) && k.ends_with(suffix))
                .collect();
            assert_eq!(hits.len(), 1, "kiln {version}: {prefix}..{suffix}");
            let (key, a) = hits[0];
            let a = a.expect("an entity");
            if used {
                assert_eq!(a.state, OdrUseState::Used, "kiln {version}: {key}: {a:?}");
                assert!(a.kinds.contains(OdrUseKind::ViaSpecialization), "{key}: {a:?}");
            } else {
                assert_eq!(a.state, OdrUseState::NotUsed, "kiln {version}: {key}: {a:?}");
            }
        }
    }
}

/// A static or `thread_local` local of a templated function, named where
/// the instantiation keeps the definition's node (a template argument, an
/// array bound): the pattern's variable and each copy are used with kind
/// `PatternInstantiated`, the pattern's variable also through the copies
/// (D3, spec/ast.md §29.6.5). A template no instantiation uses and
/// unevaluated operands leave them `NotUsed`.
#[test]
fn d3_witness_of_a_local_of_a_template() {
    let src = "template<int*> struct X {};\n\
               template<class T> int g3() { static int s; auto l = [](auto) { X<&s> x; (void)x; return 0; }; return l(1); }\n\
               int ug3 = g3<int>();\n\
               template<class T> int g4() { static int s; auto l = [](auto) { int a[&s != nullptr ? 2 : 1]; return (int)sizeof a; }; return l(1); }\n\
               int ug4 = g4<int>();\n\
               template<class T> int g6() { static int s; X<&s> x; (void)x; return 0; }\n\
               int ug6 = g6<int>();\n\
               struct Outer { template<class T> static int g7() { static int s; auto l = [](auto) { X<&s> x; (void)x; return 0; }; return l(1); } };\n\
               int ug7 = Outer::g7<int>();\n\
               template<class T> int *g5() { static int s; auto l = [](auto) { return &s; }; return l(1); }\n\
               int *ug5 = g5<int>();\n\
               template<class T> struct C { int m() { static int s; X<&s> x; (void)x; return 0; } };\n\
               int uc = C<int>().m();\n\
               template<class T> int u() { static int s; decltype(s) y = 0; return y + (int)sizeof(s) + noexcept(s); }\n\
               int uu = u<int>();\n\
               template<class T> int z() { static int s; X<&s> x; (void)x; return 0; }\n";
    let specs =
        ["g3<int>()::s", "g4<int>()::s", "g6<int>()::s", "Outer::g7<int>()::s", "C<int>::m()::s"];
    assert_used_with(src, &specs, OdrUseKind::PatternInstantiated);
    let patterns = ["g3()::s", "g4()::s", "g6()::s", "Outer::g7()::s", "C::m()::s", "g5()::s"];
    assert_used_with(src, &patterns, OdrUseKind::ViaSpecialization);
    assert_used_with(src, &["g5<int>()::s"], OdrUseKind::Named);
    // Named by a template no instantiation uses: the witness's unit was
    // never instantiated, so it gives nothing ([temp.inst]/11).
    for version in [19, 22] {
        for key in ["u()::s", "u<int>()::s", "z()::s"] {
            let a = answer_of(src, version, key);
            assert_eq!(a.state, OdrUseState::NotUsed, "kiln {version}: {key}: {a:?}");
        }
    }
    // The copies an expansion statement declares (C++26).
    let src = "template<int*> struct X {};\n\
               int f() { int r = 0; template for (auto v : {1, 2}) { static int s; X<&s> x; (void)x; r += v; } return r; }\n";
    for version in [19, 22] {
        let (by_key, dump, errors) = parse_std(src, version, true, Std::Cxx26);
        assert_eq!(errors, 0, "kiln {version}\n{dump}");
        let copies: Vec<_> = by_key.iter().filter(|(k, _)| k.starts_with("f()::s")).collect();
        assert!(copies.len() >= 3, "kiln {version}: {copies:?}");
        for (key, a) in copies {
            let a = a.expect("an entity");
            assert_eq!(a.state, OdrUseState::Used, "kiln {version}: {key}: {a:?}");
        }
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
    // The same uses, built at a template definition and kept by its
    // instantiation, stay `Implicit` there.
    let src = "unsigned long long operator\"\"_k(unsigned long long v);\n\
               template<class T> unsigned long long lit() { return 3_k; }\n\
               template unsigned long long lit<int>();\n\
               struct S { operator bool() const; };\n\
               S gs;\n\
               template<class T> bool cb2() { return !gs; }\n\
               template bool cb2<int>();\n\
               struct C2 { operator bool() const; };\n\
               C2 gc;\n\
               template<class T> void ifc() { if (gc) {} }\n\
               template void ifc<int>();\n\
               struct Q1 { operator bool() const; };\n\
               Q1 gq;\n\
               template<class T> int cq() { return gq && true ? 1 : 2; }\n\
               template int cq<int>();\n\
               struct F { using P = void (*)(int); operator P() const; };\n\
               F gf;\n\
               template<class T> void sur() { gf(1); }\n\
               template void sur<int>();\n\
               struct OP {};\n\
               int operator+(OP, OP);\n\
               OP gop;\n\
               template<class T> int opp() { return gop + gop; }\n\
               template int opp<int>();\n\
               struct R { int *begin(); int *end(); };\n\
               R gr;\n\
               template<class T> void rf() { for (int i : gr) (void)i; }\n\
               template void rf<int>();\n";
    let keys = [
        "operator\"\"_k(unsigned long long)",
        "S::operator bool() const",
        "C2::operator bool() const",
        "Q1::operator bool() const",
        "F::operator void (*)(int)() const",
        "operator+(OP, OP)",
        "R::begin()",
        "R::end()",
    ];
    for version in [19, 22] {
        for key in keys {
            let a = answer_of(src, version, key);
            assert_eq!(a.state, OdrUseState::Used, "kiln {version}: {key}: {a:?}");
            assert!(a.kinds.contains(OdrUseKind::Implicit), "kiln {version}: {key}: {a:?}");
            assert!(!a.kinds.contains(OdrUseKind::Named), "kiln {version}: {key}: {a:?}");
        }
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

/// A pattern witness is a use of the entity it names and of every entity
/// an instantiation declares from it, whatever scope declares either
/// (spec/ast.md §29.6.5): a block-scope `extern` names the namespace-scope
/// variable, before or after that variable's own declaration.
#[test]
fn d3_witness_reaches_the_entity_an_instantiation_declares() {
    let src = "template<int*> struct X {};\n\
               int ge; int gc; int gd;\n\
               template<class T> int f1() { extern int ge; X<&ge> x; (void)x; return 0; }\n\
               int u1 = f1<int>();\n\
               template<class T> int f3() { extern int gc; int a[&gc != nullptr ? 2 : 1]; return (int)sizeof a; }\n\
               int u3 = f3<int>();\n\
               template<class T> int f4() { extern int gd; return [](auto) { X<&gd> x; (void)x; return 0; }(1); }\n\
               int u4 = f4<int>();\n\
               template<class T> int h1() { extern int ha; X<&ha> x; (void)x; return 0; }\n\
               int v1 = h1<int>();\n\
               int ha;\n\
               namespace N { template<class T> int h2() { extern int hb; X<&hb> x; (void)x; return 0; } int hb; }\n\
               int v2 = N::h2<int>();\n\
               template<class T> int h3() { extern int hc; return [](auto) { X<&hc> x; (void)x; return 0; }(1); }\n\
               int v3 = h3<int>();\n\
               int hc;\n\
               template<class T> int h4() { extern int hd; X<&hd> x; (void)x; return 0; }\n\
               int hd;\n\
               template<class T> int h5() { extern int he; X<&he> x; (void)x; return 0; }\n\
               int v5 = h5<int>() + h5<long>();\n\
               int he;\n\
               template<class T> struct A { int m() { extern int hf; X<&hf> x; (void)x; return 0; } };\n\
               int v6 = A<int>().m();\n\
               int hf;\n";
    let vars = ["ge", "gc", "gd", "ha", "N::hb", "hc", "he", "hf"];
    assert_used_with(src, &vars, OdrUseKind::PatternInstantiated);
    for version in [19, 22] {
        // No instantiation declares `hd` from the template's declaration.
        let a = answer_of(src, version, "hd");
        assert_eq!(a.state, OdrUseState::NotUsed, "kiln {version}: hd: {a:?}");
    }
    // A `cleanup` function the instantiation declares from the one the
    // definition names: a block-scope function declaration, a member of
    // the current instantiation, a member of a local class.
    let src = "template<class T> int c1() { void cl(int*); int v __attribute__((cleanup(cl))) = 0; return v; }\n\
               int w1 = c1<int>();\n\
               void cl(int*) {}\n\
               template<class T> struct C {\n\
                 static void sf(int*) {}\n\
                 int m() { int v __attribute__((cleanup(sf))) = 0; return v; }\n\
               };\n\
               int w2 = C<int>().m();\n\
               template<class T> int c3() {\n\
                 struct L { static void lf(int*) {} };\n\
                 int v __attribute__((cleanup(L::lf))) = 0; return v;\n\
               }\n\
               int w3 = c3<int>();\n";
    let fns = ["cl(int *)", "C<int>::sf(int *)", "c3<int>()::L::lf(int *)"];
    assert_used_with(src, &fns, OdrUseKind::Implicit);
    // A static data member named by a class member access.
    let src = "template<int*> struct X {};\n\
               struct S { static int sc; static int sd; template<class U> static int svt; };\n\
               S gs;\n\
               template<class T> int m1(S s) { X<&s.sc> x; (void)x; return 0; }\n\
               int w3 = m1<int>(S());\n\
               template<class T> int m2() { int a[&gs.sd != nullptr ? 2 : 1]; return (int)sizeof a; }\n\
               int w4 = m2<int>();\n\
               template<class T> int m3() { X<&gs.svt<long>> x; (void)x; return 0; }\n\
               int w5 = m3<int>();\n";
    assert_used_with(src, &["S::sc", "S::sd", "S::svt<long>"], OdrUseKind::PatternInstantiated);
}

/// The kinds of a derived answer are the union over every clause that
/// applies, in no order of discovery: the same at every clang level
/// (spec/ast.md §29.6.5).
#[test]
fn derived_kinds_do_not_depend_on_the_clang_level() {
    let src = "template<int*> struct X {};\n\
               template<class T> int b1() { auto l = [](auto) { static int s; X<&s> x; (void)x; return 0; }; return l(1); }\n\
               int ub1 = b1<int>();\n\
               template<class T> int b6(T) { static int s; X<&s> x; (void)x; return [](auto) { static thread_local int t; int a[&t ? 1 : 2]; return (int)sizeof a; }(1); }\n\
               int ub6 = b6(1);\n";
    let (a, da, ea) = parse_at(src, 19, true);
    let (b, db, eb) = parse_at(src, 22, true);
    assert_eq!((ea, eb), (0, 0));
    let mut both = 0;
    for (key, x) in &a {
        let y = b.get(key).unwrap_or_else(|| panic!("kiln 22: no entity {key}"));
        let (Some(x), Some(y)) = (x, y) else { continue };
        assert_eq!((x.state, x.kinds), (y.state, y.kinds), "{key}\n{da}\n{db}");
        if x.kinds.contains(OdrUseKind::PatternInstantiated)
            && x.kinds.contains(OdrUseKind::ViaSpecialization)
        {
            both += 1;
        }
    }
    assert!(both > 0, "a copy that is itself templated has both kinds\n{da}");
}
