//! The table's checks around a requirement that failed (WP-6252, spec/ast.md
//! §18.9.3, §18.14.15): a name that did not resolve in it, or was not reached,
//! needs no row, and every other name still does. The checks run on the table
//! as it was recorded, and again after a test has damaged it.

use std::sync::Arc;

use kiln_diag::{DiagEngine, DiagId, DiagOptions, MemorySink};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions, parse_prefix};
use kiln_pp::{PpOptions, Preprocessor};
use kiln_sema::Sema;
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

/// The faults of `src` at clang level `level`, as line and message: of the
/// table as recorded, then after `damage`.
fn faults(
    level: u32,
    src: &str,
    keys: bool,
    damage: impl FnOnce(&mut Sema<'_, '_>),
) -> [Vec<(u32, String)>; 2] {
    let (sm, interner, sink) = (SourceManager::new(), Arc::new(Interner::new()), MemorySink::new());
    let diag = DiagOptions { clang_compat: level, ..DiagOptions::default() };
    let engine = DiagEngine::new(&sm, &diag, sink.clone());
    let file = sm.add_virtual("t.h", src.to_owned()).expect("location space");
    let mut pp_opts = PpOptions::new(Std::Cxx26);
    pp_opts.parser_pragmas = true;
    pp_opts.main_is_header = true;
    pp_opts.reflection = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts);
    pp.enter_main_file(file);
    let opts = ParseOptions {
        std: Std::Cxx26,
        reflection: true,
        written_refs: true,
        written_ref_keys: keys,
        verify_written_refs: true,
        clang_compat: level,
        ..ParseOptions::default()
    };
    let target = Target::for_arch(Arch::X86_64);
    let limits = ConstexprLimits::default();
    let mut unit = parse_prefix(pp, Arc::clone(&interner), &engine, target, &opts, limits);
    unit.ready.expect("prefix at rest");
    unit.sema.end_of_tu_instantiations();
    unit.sema.act_on_end_of_translation_unit();
    let read = |sema: &Sema<'_, '_>| {
        sema.report_written_ref_faults();
        let mut all: Vec<(u32, String)> = sink
            .take()
            .into_iter()
            .map(|d| {
                assert_eq!(d.id, Some(DiagId::drv_verify_written_refs), "{d:?}");
                (sm.line_col(d.span.lo).unwrap().line, d.message)
            })
            .collect();
        all.sort();
        all
    };
    assert_eq!(engine.error_count(), 0, "{:?}", sink.diagnostics());
    let recorded = read(&unit.sema);
    damage(&mut unit.sema);
    [recorded, read(&unit.sema)]
}

/// [expr.prim.req.general]/5: the instantiation check takes a name without a
/// row only in the requirement that failed and behind it in the same
/// requires-expression, for the specialization it failed for. With all rows
/// removed it reports every other one.
#[test]
fn only_names_of_a_failed_requirement_need_no_row() {
    // `A` is `N`, for which `two` fails, or `S`, for which nothing does.
    let src = "\
struct N { int one; int last; };
struct S { int one; int two; int three; int last; };
int h(...);
template<class T> struct D { int m[requires { T::one; h(^^T::two); T::three; } ? sizeof(T::last) : 2]; };
D<A> d;
template<class T> int f(int (*)[requires { ^^T::one; T::two; ^^T::three; } ? 1 : 2], decltype(T::last)) { return 0; }
int x = f<A>(nullptr, 0);
template<class T> void g() { using B = int[requires { ^^T::one; ^^T::two; ^^T::three; } ? sizeof(T::last) : 2]; }
void u() { g<A>(); }
";
    // `one` stands before the failed requirement and `last` behind the
    // requires-expression.
    let checked: [(&str, &[&str]); 2] =
        [("<N>", &["last", "one"]), ("<S>", &["last", "one", "three", "two"])];
    for (class, names) in checked {
        for level in [19, 22] {
            let [recorded, damaged] = faults(level, &src.replace("<A>", class), false, |sema| {
                sema.ast.written_refs.drop_specs_since(0, |_| true);
            });
            assert_eq!(recorded, [], "{class} {level}");
            let mut found: Vec<(u32, &str)> = damaged
                .iter()
                .map(|(l, m)| (*l, m.split('\'').nth(1).unwrap_or_default()))
                .collect();
            found.sort_unstable();
            let want: Vec<(u32, &str)> =
                [4, 6, 8].into_iter().flat_map(|l| names.iter().map(move |&n| (l, n))).collect();
            assert_eq!(found, want, "{class} {level}: {damaged:?}");
        }
    }
}

/// §18.14.15: the check of the alias marks leaves out a name that an
/// incomplete key lists as skipped, and only that one. `two` fails for `N`,
/// `one` for `M`, so both keys are incomplete, each with another skipped name.
/// Without its row for `one`, which it reached, the key of `N` is reported.
#[test]
fn an_alias_key_needs_no_mark_only_for_a_name_it_skipped() {
    use kiln_ast::written_refs::SubstKind;
    for reflect in ["^^", ""] {
        let src = format!(
            "\
struct N {{ int one; int three; }};
struct M {{ int two; int three; }};
struct S {{ int one; int two; int three; }};
template<class T> using A = decltype(sizeof(int[requires {{
  {reflect}T::one;
  {reflect}T::two;
  {reflect}T::three;
}} ? 1 : 2]));
A<S> s; A<N> n; A<M> m;
"
        );
        for level in [19, 22] {
            let [recorded, damaged] = faults(level, &src, true, |sema| {
                let refs = &sema.ast.written_refs;
                let (id, entry) = refs
                    .subst_keys()
                    .filter(|&(id, k)| {
                        k.kind == SubstKind::Alias && refs.subst_skipped_names(id).len() == 1
                    })
                    .find_map(|(id, _)| {
                        let row = refs.subst_rows(id).iter().find(|r| r.entity.is_some())?;
                        Some((id, row.entry))
                    })
                    .expect("the key of `N` holds a row for `one` and skipped `three`");
                assert_eq!(sema.ast.written_refs.unbind_subst_rows(id, entry), 1);
            });
            assert_eq!(recorded, [], "{reflect} {level}");
            let want = "incomplete Alias key for 'A' has an uncovered row without a alias mark";
            let found = damaged.iter().any(|(line, m)| *line == 5 && m.contains(want));
            assert!(found, "{reflect} {level}: {damaged:?}");
        }
    }
}

/// A requirement that fails goes on with the substitution, so the default
/// argument or alias around it commits its key, whatever the operand; the key
/// is no certificate (WP-6252). The dump alone and with keys, at both levels.
#[test]
fn a_failed_requirement_leaves_the_enclosing_default_or_alias_key() {
    use kiln_ast::written_refs::SubstKind;
    const OPERANDS: [&str; 9] = [
        "^^T::zz",
        "^^typename T::zz",
        "^^T::template zz<int>",
        "[:^^T::zz:]",
        "^^T::type::zz",
        "T::zz",
        "typename T::zz",
        "&T::zz",
        "sizeof(T::zz)",
    ];
    // `%` is the operand.
    const REQUIRES: [&str; 5] = [
        "requires { %; }",
        "!requires { %; }",
        "requires { requires requires { %; }; }",
        "requires { %; } && true",
        "requires { ^^T::ok; %; }",
    ];
    // `R` is the requires-expression.
    const HOLDERS: [(SubstKind, &str); 10] = [
        (SubstKind::DefaultArg, "template<class T, bool B = R> struct D {}; D<N> d;"),
        (SubstKind::DefaultArg, "template<class T, class U = Q<R>> struct D {}; D<N> d;"),
        (SubstKind::DefaultArg, "template<class T, bool B = R> int v = 0; int x = v<N>;"),
        (SubstKind::DefaultArg, "template<class T, bool B = R> using A = Q<B>; A<N> a;"),
        (
            SubstKind::DefaultArg,
            "struct O { template<class T, bool B = R> struct D {}; }; O::D<N> d;",
        ),
        (
            SubstKind::DefaultArg,
            "template<class W> struct O { template<class T, bool B = R> struct D {}; }; O<int>::D<N> d;",
        ),
        (SubstKind::Alias, "template<class T> using X = Q<R>; X<N> x;"),
        (SubstKind::Alias, "template<class T> using X = int[R ? 1 : 2]; X<N> x;"),
        (
            SubstKind::Alias,
            "template<class T> using Y = Q<R>; template<class T> using X = Y<T>; X<N> x;",
        ),
        (
            SubstKind::Alias,
            "template<class T> using X = Q<R>; template<class T> struct H { X<T> x; }; H<N> h;",
        ),
    ];
    for (kind, holder) in HOLDERS {
        for requires in REQUIRES {
            for operand in OPERANDS {
                let requires = requires.replace('%', operand);
                let src = format!(
                    "struct N {{ int ok; struct type {{}}; }};\ntemplate<bool> struct Q {{}};\n{}\n",
                    holder.replace('R', &requires)
                );
                for (level, keys) in [(19, false), (22, false), (19, true), (22, true)] {
                    let [recorded, _] = faults(level, &src, keys, |sema| {
                        let refs = &sema.ast.written_refs;
                        let certified = refs.subst_certified(&sema.ast);
                        let of_kind: Vec<_> =
                            refs.subst_keys().filter(|k| k.1.kind == kind).collect();
                        assert_eq!(!of_kind.is_empty(), keys, "{level}: {src}");
                        // An alias key for its other argument has no name to read.
                        let wrong = of_kind.iter().any(|&(id, _)| {
                            certified[id.index()] && !refs.subst_rows(id).is_empty()
                        });
                        assert!(!wrong, "{level}: {src}");
                    });
                    assert_eq!(recorded, [], "{level} keys={keys}: {src}");
                }
            }
        }
    }
}
