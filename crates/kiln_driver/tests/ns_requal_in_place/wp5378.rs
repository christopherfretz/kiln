//! Split-session twins with untouched macro-produced namespace reopenings
//! (`[namespace.def]`, `[temp.expl.spec]`, `[temp.class.spec]`, WP-5378).
//!
//! Macro-produced openings of `legacy::yaml` are never listed in
//! `edited_openings` (so they stay wholly `Retained`), while plain-text
//! openings are split or moved to `mason::yaml` via
//! `RequalSession::with_nested_split_segments`. Every certified output is
//! compiled and run with both `clang++-19` and `clang++-22`.

use kiln_ast::DeclId;
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{NsRef, SplitRedeclarations};
use kiln_ast::written_refs::{RefRole, WrittenRefId};
use kiln_driver::front_end::FrontEnd;
use kiln_driver::{
    LandingReason, OpeningWrapSegment, RequalReason, RequalSession, SplitSegmentRefusal, SplitSide,
    projected_respell_target, respell_admissible, respell_admissible_projected,
    respell_admissible_written,
};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use super::member::clang;
use super::*;

fn at(fe: &FrontEnd<'_, '_>, src: &str, needle: &str, plus: usize) -> Loc {
    let offset = src.find(needle).unwrap_or_else(|| panic!("missing {needle}")) + plus;
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap())
}

fn namespace(fe: &FrontEnd<'_, '_>, path: &[&str]) -> DeclId {
    let ast = fe.ast;
    let mut ns = ast.tu;
    for name in path {
        let found = ast
            .lookup_local(ns, DeclName::ident(ast.symbols().intern(name)))
            .iter()
            .next()
            .unwrap_or_else(|| panic!("missing namespace {name}"));
        ns = ast.primary_context(found);
    }
    ns
}

/// First plain (file-spelled, non-macro) lexical opening of `ns_path`.
fn plain_opening(fe: &FrontEnd<'_, '_>, ns_path: &[&str]) -> DeclId {
    let ast = fe.ast;
    let ns = namespace(fe, ns_path);
    ast.namespace_defs()
        .find(|d| ast.primary_context(d.decl) == ns && !d.namespace_kw.is_macro())
        .unwrap_or_else(|| panic!("missing plain opening for {ns_path:?}"))
        .decl
}

/// First macro-produced lexical opening of `ns_path`.
fn macro_opening(fe: &FrontEnd<'_, '_>, ns_path: &[&str]) -> DeclId {
    let ast = fe.ast;
    let ns = namespace(fe, ns_path);
    ast.namespace_defs()
        .find(|d| ast.primary_context(d.decl) == ns && d.namespace_kw.is_macro())
        .unwrap_or_else(|| panic!("missing macro opening for {ns_path:?}"))
        .decl
}

/// Builds a nested split session on `legacy` -> `mason` cutting the single
/// plain `namespace legacy { namespace yaml { ... } }` opening at `cut_needle`
/// (`Retained` before `cut_needle`, `Moved` from `cut_needle` on). Any
/// macro-produced opening is omitted from `edited_openings` (wholly `Retained`).
fn split_legacy_yaml_at<'a>(
    fe: &'a FrontEnd<'_, '_>,
    src: &str,
    cut_needle: &str,
) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal> {
    let ast = fe.ast;
    let root = namespace(fe, &["legacy"]);
    let legacy_op = plain_opening(fe, &["legacy"]);
    let yaml_op = plain_opening(fe, &["legacy", "yaml"]);
    let cut = at(fe, src, cut_needle, 0);
    let seg = |opening, start, end, side| OpeningWrapSegment { opening, start, end, side };
    let segments = [
        seg(legacy_op, None, Some(cut), SplitSide::Retained),
        seg(legacy_op, Some(cut), None, SplitSide::Moved),
        seg(yaml_op, None, Some(cut), SplitSide::Retained),
        seg(yaml_op, Some(cut), None, SplitSide::Moved),
    ];
    RequalSession::with_nested_split_segments(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        root,
        &[legacy_op, yaml_op],
        &segments,
        ast.symbols().intern("mason"),
        &[],
    )
}

/// Builds a nested split session on `legacy` -> `mason` moving the single plain
/// `namespace legacy { namespace yaml { ... } }` opening whole while keeping
/// any macro-produced opening wholly `Retained`.
fn move_plain_legacy_yaml_whole<'a>(
    fe: &'a FrontEnd<'_, '_>,
) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal> {
    let ast = fe.ast;
    let root = namespace(fe, &["legacy"]);
    let legacy_op = plain_opening(fe, &["legacy"]);
    let yaml_op = plain_opening(fe, &["legacy", "yaml"]);
    let seg =
        |opening| OpeningWrapSegment { opening, start: None, end: None, side: SplitSide::Moved };
    RequalSession::with_nested_split_segments(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        root,
        &[legacy_op, yaml_op],
        &[seg(legacy_op), seg(yaml_op)],
        ast.symbols().intern("mason"),
        &[],
    )
}

fn syms(fe: &FrontEnd<'_, '_>, spelling: &str) -> (Vec<Symbol>, bool) {
    let rooted = spelling.starts_with("::");
    let path = spelling
        .trim_start_matches("::")
        .split("::")
        .filter(|s| !s.is_empty())
        .map(|n| fe.ast.symbols().intern(n))
        .collect();
    (path, rooted)
}

fn ask(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    replaced: u8,
    spelling: &str,
) -> String {
    let show = |r: Result<Vec<Symbol>, RequalReason>| match r {
        Ok(path) => {
            let names: Vec<_> = path.iter().map(|s| fe.ast.symbols().as_str(*s)).collect();
            format!("ok {}", names.join("::"))
        }
        Err(reason) => format!("{reason:?}"),
    };
    match spelling {
        "=" => show(respell_admissible(session, row, 0, NsRef::Real(fe.ast.tu), false)),
        "*" => show(respell_admissible_projected(session, row, replaced, false)),
        "::*" => show(respell_admissible_projected(session, row, replaced, true)),
        _ => {
            let (path, rooted) = syms(fe, spelling);
            let target = match projected_respell_target(session, row, replaced) {
                Ok(target) => target,
                Err(reason) => return format!("target {reason:?}"),
            };
            show(
                respell_admissible_written(session, row, replaced, target, &path, rooted)
                    .map(|()| path),
            )
        }
    }
}

fn row_at(fe: &FrontEnd<'_, '_>, src: &str, spelled: &str, role: RefRole) -> WrittenRefId {
    let plus = spelled.find('^').unwrap_or_else(|| spelled.rfind("::").map_or(0, |i| i + 2));
    let clean = spelled.replace('^', "");
    let loc = at(fe, src, &clean, plus);
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| {
            (r.role == role && (fe.sm.spelling_loc(r.range.lo) == loc || r.range.lo == loc))
                .then_some(id)
        })
        .unwrap_or_else(|| panic!("missing {role:?} row for {clean}"))
}

fn oracle(program: &str, error: Option<&str>) {
    let sources = Sources::new("", "");
    for compat in ["19", "22"] {
        clang(&sources, compat, program, error);
    }
}

/// Split-session twin with `Trait` retained and `Seq` / `SeqBase` moved:
/// requalifying `Trait<T>` (both as a base specifier and as a template-name in
/// a dependent qualified-id `Trait<T>::flow`) to `legacy::yaml::Trait<T>`
/// certifies, while keeping `Trait<T>` unqualified refuses (`QualifierUnstable`).
#[test]
fn wp5378_retained_primary_requalified_certifies_and_unqualified_refuses() {
    const SRC: &str = "\
#define REGISTER(T) namespace legacy { namespace yaml { template <> struct Trait<T> { static constexpr int flow = 1; }; } }
namespace legacy {
namespace yaml {
template <class T> struct Trait { static constexpr int flow = 0; };
template <class T> struct SeqBase : Trait<T> {};
template <class T> struct Seq { static constexpr int v = Trait<T>::flow; };
}
}
REGISTER(int)
int main() { return !(legacy::yaml::Seq<int>::v == 1 && legacy::yaml::SeqBase<int>::flow == 1); }
";
    for compat in ["19", "22"] {
        Sources::new("", SRC).check(compat, |fe| {
            let session = split_legacy_yaml_at(fe, SRC, "template <class T> struct SeqBase")
                .unwrap_or_else(|e| panic!("compat={compat}: {e:?}"));
            for (needle, role) in
                [("SeqBase : ^Trait<T>", RefRole::Base), ("v = ^Trait<T>::flow", RefRole::Nns)]
            {
                let id = row_at(fe, SRC, needle, role);
                // Unqualified kept: refused.
                assert_eq!(
                    ask(fe, &session, id, 0, "="),
                    "QualifierUnstable",
                    "c{compat} {needle}"
                );
                // Requalified to retained namespace: certified.
                for query in ["*", "::*", "legacy::yaml", "::legacy::yaml"] {
                    assert_eq!(
                        ask(fe, &session, id, 0, query),
                        "ok legacy::yaml",
                        "c{compat} {needle} {query}"
                    );
                }
            }
        });
    }
    let edited = SRC
        .replace(
            "template <class T> struct SeqBase : Trait<T> {};",
            "} }\nnamespace mason { namespace yaml {\ntemplate <class T> struct SeqBase : legacy::yaml::Trait<T> {};",
        )
        .replace("Trait<T>::flow", "legacy::yaml::Trait<T>::flow")
        .replace("legacy::yaml::Seq", "mason::yaml::Seq");
    oracle(&edited, None);
    oracle(
        &edited.replace("legacy::yaml::Trait<T>::flow", "Trait<T>::flow"),
        Some("no template named 'Trait'"),
    );
}

/// Moving a class, variable, or function template primary while a
/// macro-produced explicit specialization stays retained refuses lookup and
/// ownership queries (`QualifierUnstable` backed by `SplitRedeclaration`), and
/// `split_redeclarations` / `split_ref_redeclarations` name the macro's
/// retained specialization.
#[test]
fn wp5378_moved_primary_with_retained_macro_specialization_refuses() {
    const SRC: &str = "\
#define REGISTER(T) namespace legacy { namespace yaml { template <> struct Trait<T> { static constexpr int flow = 1; }; } }
namespace legacy {
namespace yaml {
template <class T> struct Trait { static constexpr int flow = 0; };
template <class T> int in_moved() { return Trait<T>::flow; }
}
}
REGISTER(int)
int main() { return !(legacy::yaml::Trait<int>::flow == 1 && legacy::yaml::in_moved<int>() == 1); }
";
    for compat in ["19", "22"] {
        Sources::new("", SRC).check(compat, |fe| {
            let session = move_plain_legacy_yaml_whole(fe)
                .unwrap_or_else(|e| panic!("compat={compat}: {e:?}"));
            let yaml_ns = namespace(fe, &["legacy", "yaml"]);
            let trait_primary = fe
                .ast
                .lookup_local(yaml_ns, DeclName::ident(fe.ast.symbols().intern("Trait")))
                .iter()
                .next()
                .unwrap();

            assert_eq!(
                session.projected_owner(trait_primary),
                Err(RequalReason::QualifierUnstable)
            );
            let SplitRedeclarations::Opposite(opp) =
                session.split_redeclarations(trait_primary).unwrap()
            else {
                panic!("c{compat}: expected Opposite");
            };
            assert_eq!(opp.len(), 1, "c{compat}: {opp:?}");
            assert_eq!(opp[0].side, SplitSide::Retained, "c{compat}: {opp:?}");
            let macro_spec = opp[0].decl;

            // Reference inside the moved opening keeping `Trait<T>::flow` unchanged
            // must NOT fail open when a retained specialization exists.
            let in_moved_row = row_at(fe, SRC, "return ^Trait<T>::flow", RefRole::Nns);
            assert_eq!(
                ask(fe, &session, in_moved_row, 0, "="),
                "QualifierUnstable",
                "c{compat}: moved-side lookup must refuse split specialization"
            );
            assert_eq!(
                ask(fe, &session, in_moved_row, 0, "*"),
                "QualifierUnstable",
                "c{compat}: projected respell inside moved opening must refuse"
            );
            let SplitRedeclarations::Opposite(in_moved_opp) =
                session.split_ref_redeclarations(in_moved_row).unwrap()
            else {
                panic!("c{compat}: expected Opposite for in_moved_row");
            };
            assert_eq!(in_moved_opp.len(), 1, "c{compat}: {in_moved_opp:?}");
            assert_eq!(in_moved_opp[0].decl, macro_spec);
            assert_eq!(in_moved_opp[0].side, SplitSide::Retained);

            // Reference from `main()` refuses both unchanged and projected respell,
            // reporting both the moved primary and the retained macro specialization.
            let main_row = row_at(fe, SRC, "legacy::yaml::^Trait<int>::flow", RefRole::Nns);
            assert_eq!(ask(fe, &session, main_row, 2, "="), "QualifierUnstable");
            assert_eq!(ask(fe, &session, main_row, 2, "*"), "QualifierUnstable");
            let SplitRedeclarations::Opposite(main_opp) =
                session.split_ref_redeclarations(main_row).unwrap()
            else {
                panic!("c{compat}: expected Opposite for main_row");
            };
            assert!(
                main_opp.iter().any(|e| e.decl == macro_spec && e.side == SplitSide::Retained),
                "c{compat}: expected macro spec in {main_opp:?}"
            );
            assert!(
                main_opp.iter().any(|e| e.side == SplitSide::Moved),
                "c{compat}: expected moved primary in {main_opp:?}"
            );
        });
    }
    let broken = SRC
        .replace("namespace legacy {\nnamespace yaml {", "namespace mason {\nnamespace yaml {")
        .replace("legacy::yaml::in_moved", "mason::yaml::in_moved")
        .replace("legacy::yaml::Trait", "mason::yaml::Trait");
    oracle(&broken, Some("explicit specialization of undeclared template"));
}

/// Plain-text partial specialization moved while the primary template stays
/// retained refuses direct unchanged lookup (`=`) as well as projected queries
/// (`QualifierUnstable` backed by `SplitRedeclaration`), naming the moved
/// partial specialization.
#[test]
fn wp5378_moved_plain_partial_specialization_with_retained_primary_refuses() {
    const SRC: &str = "\
#define REGISTER(T) namespace legacy { namespace yaml { template <> struct Trait<T> { static constexpr int flow = 1; }; } }
namespace legacy {
namespace yaml {
template <class T> struct Trait { static constexpr int flow = 0; };
template <class T> struct Trait<T *> { static constexpr int flow = 2; };
}
}
REGISTER(int)
int main() { return !(legacy::yaml::Trait<int>::flow == 1 && legacy::yaml::Trait<int *>::flow == 2); }
";
    for compat in ["19", "22"] {
        Sources::new("", SRC).check(compat, |fe| {
            let session = split_legacy_yaml_at(fe, SRC, "template <class T> struct Trait<T *>")
                .unwrap_or_else(|e| panic!("compat={compat}: {e:?}"));
            let yaml_ns = namespace(fe, &["legacy", "yaml"]);
            let trait_primary = fe
                .ast
                .lookup_local(yaml_ns, DeclName::ident(fe.ast.symbols().intern("Trait")))
                .iter()
                .next()
                .unwrap();

            assert_eq!(
                session.projected_owner(trait_primary),
                Err(RequalReason::QualifierUnstable)
            );
            let SplitRedeclarations::Opposite(opp) =
                session.split_redeclarations(trait_primary).unwrap()
            else {
                panic!("c{compat}: expected Opposite");
            };
            assert_eq!(opp.len(), 1, "c{compat}: {opp:?}");
            assert_eq!(opp[0].side, SplitSide::Moved, "c{compat}: {opp:?}");
            let moved_partial = opp[0].decl;

            // Keeping `legacy::yaml::Trait<int *>::flow` unchanged must NOT fail open.
            let ptr_row = row_at(fe, SRC, "legacy::yaml::^Trait<int *>::flow", RefRole::Nns);
            assert_eq!(
                ask(fe, &session, ptr_row, 2, "="),
                "QualifierUnstable",
                "c{compat}: kept reference to retained primary with moved partial spec must refuse"
            );
            assert_eq!(ask(fe, &session, ptr_row, 2, "*"), "QualifierUnstable");
            let SplitRedeclarations::Opposite(ref_opp) =
                session.split_ref_redeclarations(ptr_row).unwrap()
            else {
                panic!("c{compat}: expected Opposite for ptr_row");
            };
            assert!(
                ref_opp.iter().any(|e| e.decl == moved_partial && e.side == SplitSide::Moved),
                "c{compat}: expected moved partial spec in {ref_opp:?}"
            );
        });
    }
    let broken = SRC.replace(
        "template <class T> struct Trait<T *>",
        "} }\nnamespace mason { namespace yaml {\ntemplate <class T> struct Trait<T *>",
    );
    oracle(&broken, Some("explicit specialization of undeclared template"));
}

/// Reduced traits-header shape: `has_X` detection via `test<X<T>>` plus the
/// three `yamlize` uses of `X<T>`, where `X` is unpinned and moved with its
/// plain specializations while an unrelated template `SeqElem` is pinned by a
/// macro reopening. All four `X<T>` sites stay unqualified (`Same`).
#[test]
fn wp5378_reduced_traits_header_unpinned_family_stays_same() {
    const SRC: &str = "\
#define REGISTER_SEQ(T) namespace legacy { namespace yaml { template <> struct SeqElem<T> { static constexpr bool flow = true; }; } }
namespace legacy {
namespace yaml {
template <class T> struct SeqElem { static constexpr bool flow = false; };
struct IO { int scalar(const char *s, int q) { return q + (s[0] != 0); } };
enum class QuotingType { None, Single };
template <class T> struct X;
template <> struct X<int> {
  static void output(int, IO &, const char *&buf) { buf = \"ok\"; }
  static QuotingType mustQuote(const char *) { return QuotingType::None; }
  static const char *input(const char *, IO &, int &v) { v = 42; return \"\"; }
};
template <class T> struct has_X {
  template <class U> static char test(decltype(&U::output), decltype(&U::mustQuote), decltype(&U::input));
  template <class U> static int test(...);
  static constexpr bool value = (sizeof(test<X<T>>(nullptr, nullptr, nullptr)) == 1);
};
template <class T> int yamlize(IO &io, T &val) {
  const char *buf = \"\";
  X<T>::output(val, io, buf);
  int r = io.scalar(buf, int(X<T>::mustQuote(buf)));
  const char *err = X<T>::input(buf, io, val);
  return r + (err[0] == 0);
}
}
}
REGISTER_SEQ(int)
int main() {
  static_assert(legacy::yaml::has_X<int>::value);
  static_assert(legacy::yaml::SeqElem<int>::flow);
  legacy::yaml::IO io;
  int v = 0;
  int r = legacy::yaml::yamlize(io, v);
  return !(r == 2 && v == 42);
}
";
    for compat in ["19", "22"] {
        Sources::new("", SRC).check(compat, |fe| {
            let session = split_legacy_yaml_at(fe, SRC, "struct IO")
                .unwrap_or_else(|e| panic!("compat={compat}: {e:?}"));
            for (needle, role) in [
                ("test<^X<T>>", RefRole::Template),
                ("^X<T>::output", RefRole::Nns),
                ("^X<T>::mustQuote", RefRole::Nns),
                ("^X<T>::input", RefRole::Nns),
            ] {
                let id = row_at(fe, SRC, needle, role);
                assert_eq!(ask(fe, &session, id, 0, "="), "ok ", "c{compat} {needle}");
            }
        });
    }
    let edited = SRC
        .replace("struct IO {", "} }\nnamespace mason { namespace yaml {\nstruct IO {")
        .replace("legacy::yaml::has_X", "mason::yaml::has_X")
        .replace("legacy::yaml::IO", "mason::yaml::IO")
        .replace("legacy::yaml::yamlize", "mason::yaml::yamlize");
    oracle(&edited, None);
}

/// Reduced traits-header shape plus a `DECLARE_SCALAR`-shaped macro expansion
/// specializing `X<long>`: `X` (with `IO` and `QuotingType`) stays pinned in
/// `legacy::yaml`, while `has_X` and `yamlize` move to `mason::yaml`. All four
/// `X<T>` sites refuse unqualified (`=`) and certify requalified to
/// `legacy::yaml`.
#[test]
fn wp5378_scalar_macro_pins_template_and_requires_requalification() {
    const SRC: &str = "\
#define REGISTER_SEQ(T) namespace legacy { namespace yaml { template <> struct SeqElem<T> { static constexpr bool flow = true; }; } }
#define DECLARE_SCALAR(T) namespace legacy { namespace yaml { template <> struct X<T> { static void output(T, IO &, const char *&buf) { buf = \"ok\"; } static QuotingType mustQuote(const char *) { return QuotingType::None; } static const char *input(const char *, IO &, T &v) { v = 7; return \"\"; } }; } }
namespace legacy {
namespace yaml {
struct IO { int scalar(const char *s, int q) { return q + (s[0] != 0); } };
enum class QuotingType { None, Single };
template <class T> struct SeqElem { static constexpr bool flow = false; };
template <class T> struct X;
template <> struct X<int> {
  static void output(int, IO &, const char *&buf) { buf = \"ok\"; }
  static QuotingType mustQuote(const char *) { return QuotingType::None; }
  static const char *input(const char *, IO &, int &v) { v = 42; return \"\"; }
};
template <class T> struct has_X {
  template <class U> static char test(decltype(&U::output), decltype(&U::mustQuote), decltype(&U::input));
  template <class U> static int test(...);
  static constexpr bool value = (sizeof(test<X<T>>(nullptr, nullptr, nullptr)) == 1);
};
template <class T> int yamlize(IO &io, T &val) {
  const char *buf = \"\";
  X<T>::output(val, io, buf);
  int r = io.scalar(buf, int(X<T>::mustQuote(buf)));
  const char *err = X<T>::input(buf, io, val);
  return r + (err[0] == 0);
}
}
}
REGISTER_SEQ(int)
DECLARE_SCALAR(long)
int main() {
  static_assert(legacy::yaml::has_X<int>::value);
  static_assert(legacy::yaml::has_X<long>::value);
  legacy::yaml::IO io;
  long v = 0;
  int r = legacy::yaml::yamlize(io, v);
  return !(r == 2 && v == 7);
}
";
    for compat in ["19", "22"] {
        Sources::new("", SRC).check(compat, |fe| {
            let session = split_legacy_yaml_at(fe, SRC, "template <class T> struct has_X")
                .unwrap_or_else(|e| panic!("compat={compat}: {e:?}"));
            for (needle, role) in [
                ("test<^X<T>>", RefRole::Template),
                ("^X<T>::output", RefRole::Nns),
                ("^X<T>::mustQuote", RefRole::Nns),
                ("^X<T>::input", RefRole::Nns),
                ("yamlize(^IO &io", RefRole::Type),
            ] {
                let id = row_at(fe, SRC, needle, role);
                assert_eq!(
                    ask(fe, &session, id, 0, "="),
                    "QualifierUnstable",
                    "c{compat} {needle}"
                );
                for query in ["*", "legacy::yaml", "::legacy::yaml"] {
                    assert_eq!(
                        ask(fe, &session, id, 0, query),
                        "ok legacy::yaml",
                        "c{compat} {needle} {query}"
                    );
                }
            }
        });
    }
    let edited = SRC
        .replace(
            "template <class T> struct has_X {",
            "} }\nnamespace mason { namespace yaml {\ntemplate <class T> struct has_X {",
        )
        .replace("test<X<T>>", "test<legacy::yaml::X<T>>")
        .replace("X<T>::output", "legacy::yaml::X<T>::output")
        .replace("X<T>::mustQuote", "legacy::yaml::X<T>::mustQuote")
        .replace("X<T>::input", "legacy::yaml::X<T>::input")
        .replace("yamlize(IO &io", "yamlize(legacy::yaml::IO &io")
        .replace("legacy::yaml::has_X", "mason::yaml::has_X")
        .replace("legacy::yaml::yamlize", "mason::yaml::yamlize");
    oracle(&edited, None);
}

/// Unqualified call found by ADL through a retained specialization argument
/// while the function moved to `mason::yaml` refuses unchanged (`=`) and
/// certifies when explicitly qualified (`mason::yaml::helper`).
#[test]
fn wp5378_adl_through_retained_specialization_argument_refuses() {
    const SRC: &str = "\
#define REGISTER(T) namespace legacy { namespace yaml { template <> struct Trait<T> { int v; }; } }
namespace legacy {
namespace yaml {
template <class T> struct Trait { int v; };
template <class T> int helper(Trait<T> x) { return x.v + 1; }
}
}
REGISTER(int)
int use_adl() { return helper(legacy::yaml::Trait<int>{41}); }
int main() { return !(use_adl() == 42); }
";
    for compat in ["19", "22"] {
        Sources::new("", SRC).check(compat, |fe| {
            let session = split_legacy_yaml_at(fe, SRC, "template <class T> int helper")
                .unwrap_or_else(|e| panic!("compat={compat}: {e:?}"));
            let id = row_at(fe, SRC, "return ^helper(", RefRole::Expr);
            assert_eq!(ask(fe, &session, id, 0, "="), "QualifierUnstable");
            assert_eq!(ask(fe, &session, id, 0, "mason::yaml"), "ok mason::yaml");
            assert_eq!(ask(fe, &session, id, 0, "*"), "ok mason::yaml");
        });
    }
    let unrequalified = SRC.replace(
        "template <class T> int helper(Trait<T> x)",
        "} }\nnamespace mason { namespace yaml {\ntemplate <class T> int helper(legacy::yaml::Trait<T> x)",
    );
    oracle(&unrequalified, Some("use of undeclared identifier 'helper'"));
    oracle(&unrequalified.replace("return helper(", "return mason::yaml::helper("), None);
}

/// Macro argument naming a type by its old path inside an untouched (`Retained`)
/// TU-scope macro-produced opening of the split root certifies ONLY when:
/// - the type moves and the macro argument is requalified (`mason::yaml::Hex64`), or
/// - the type stays pinned (`Retained`) and the macro argument stays unchanged (`=`).
///
/// Refused controls pin every guard of the retained-opening exemption:
/// 1. Moved type with argument kept unrequalified (`QualifierUnstable`).
/// 2. Edited token in the macro body (`Landing(EarlierInExpansion)`).
/// 3. Macro opening explicitly listed in `edited_openings` (`Landing(EarlierInExpansion)`).
/// 4. Non-TU-scope opening (`namespace outer { REGISTER_INNER(...) }`, `Landing(EarlierInExpansion)`).
/// 5. Opening of an unrelated namespace (`namespace other { ... }`, `Landing(EarlierInExpansion)`).
/// 6. Half-macro opening not wholly inside one outermost invocation (`Landing(EarlierInExpansion)`).
/// 7. Nested namespace name colliding with an unrooted qualifier leader (`Landing(EarlierInExpansion)`).
#[test]
#[allow(clippy::too_many_lines)]
fn wp5378_macro_argument_requalified_or_pinned_and_refused_controls() {
    // --- Positive 1: Hex64 moved, argument requalified (direct and nested macro) ---
    const MOVED_SRC: &str = "\
#define REGISTER(T) namespace legacy { namespace yaml { template <> struct Trait<T> { static constexpr int flow = 1; }; } }
#define OUTER(T) REGISTER(T)
namespace legacy {
namespace yaml {
template <class T> struct Trait { static constexpr int flow = 0; };
struct Hex64 { int v; };
struct Hex32 { int v; };
}
}
REGISTER(legacy::yaml::Hex64)
OUTER(legacy::yaml::Hex32)
int main() { return !(legacy::yaml::Trait<legacy::yaml::Hex64>::flow == 1 && legacy::yaml::Trait<legacy::yaml::Hex32>::flow == 1); }
";
    for compat in ["19", "22"] {
        Sources::new("", MOVED_SRC).check(compat, |fe| {
            let session = split_legacy_yaml_at(fe, MOVED_SRC, "struct Hex64")
                .unwrap_or_else(|e| panic!("compat={compat}: {e:?}"));
            for needle in ["REGISTER(legacy::yaml::^Hex64)", "OUTER(legacy::yaml::^Hex32)"] {
                let id = row_at(fe, MOVED_SRC, needle, RefRole::Type);
                // Refused control 1: moved type with argument kept unrequalified.
                assert_eq!(
                    ask(fe, &session, id, 2, "="),
                    "QualifierUnstable",
                    "c{compat} {needle}"
                );
                for query in ["mason::yaml", "::mason::yaml", "*", "::*"] {
                    assert_eq!(
                        ask(fe, &session, id, 2, query),
                        "ok mason::yaml",
                        "c{compat} {needle} {query}"
                    );
                }
            }
        });
    }
    let moved_edited = MOVED_SRC
        .replace("struct Hex64", "} }\nnamespace mason { namespace yaml {\nstruct Hex64")
        .replace("REGISTER(legacy::yaml::Hex64)", "REGISTER(mason::yaml::Hex64)")
        .replace("OUTER(legacy::yaml::Hex32)", "OUTER(mason::yaml::Hex32)")
        .replace("Trait<legacy::yaml::Hex64>", "Trait<mason::yaml::Hex64>")
        .replace("Trait<legacy::yaml::Hex32>", "Trait<mason::yaml::Hex32>");
    oracle(&moved_edited, None);
    oracle(
        &moved_edited.replace("REGISTER(mason::yaml::Hex64)", "REGISTER(legacy::yaml::Hex64)"),
        Some("no member named 'Hex64'"),
    );

    // --- Positive 2: Hex64 pinned (Retained), argument kept unchanged (`=`) ---
    let pinned_src = "\
#define REGISTER(T) namespace legacy { namespace yaml { template <> struct Trait<T> { static constexpr int flow = 1; }; } }
namespace legacy {
namespace yaml {
template <class T> struct Trait { static constexpr int flow = 0; };
struct Hex64 { int v; };
struct OtherMoved { int v; };
}
}
REGISTER(legacy::yaml::Hex64)
int main() { return !(legacy::yaml::Trait<legacy::yaml::Hex64>::flow == 1); }
";
    for compat in ["19", "22"] {
        Sources::new("", pinned_src).check(compat, |fe| {
            let session = split_legacy_yaml_at(fe, pinned_src, "struct OtherMoved")
                .unwrap_or_else(|e| panic!("compat={compat}: {e:?}"));
            let id = row_at(fe, pinned_src, "REGISTER(legacy::yaml::^Hex64)", RefRole::Type);
            assert_eq!(ask(fe, &session, id, 2, "="), "ok ", "c{compat} pinned arg");
        });
    }
    let pinned_edited = pinned_src
        .replace("struct OtherMoved", "} }\nnamespace mason { namespace yaml {\nstruct OtherMoved");
    oracle(&pinned_edited, None);

    // --- Refused control 2: edited token in macro BODY (not a macro argument) ---
    let body_tok_src = "\
#define REGISTER_BODY namespace legacy { namespace yaml { template <> struct Trait<legacy::yaml::Hex64> { static constexpr int flow = 1; }; } }
namespace legacy {
namespace yaml {
template <class T> struct Trait { static constexpr int flow = 0; };
struct Hex64 { int v; };
}
}
REGISTER_BODY
int main() { return !(legacy::yaml::Trait<legacy::yaml::Hex64>::flow == 1); }
";
    for compat in ["19", "22"] {
        Sources::new("", body_tok_src).check(compat, |fe| {
            let session = split_legacy_yaml_at(fe, body_tok_src, "struct Hex64")
                .unwrap_or_else(|e| panic!("compat={compat}: {e:?}"));
            let id = row_at(fe, body_tok_src, "Trait<legacy::yaml::^Hex64>", RefRole::Type);
            assert_eq!(
                ask(fe, &session, id, 2, "mason::yaml"),
                format!("{:?}", RequalReason::Landing(LandingReason::EarlierInExpansion)),
                "c{compat} body token must refuse EarlierInExpansion"
            );
        });
    }

    // --- Refused control 3: macro opening explicitly listed in `edited_openings` ---
    for compat in ["19", "22"] {
        Sources::new("", MOVED_SRC).check(compat, |fe| {
            let ast = fe.ast;
            let root = namespace(fe, &["legacy"]);
            let legacy_plain = plain_opening(fe, &["legacy"]);
            let yaml_plain = plain_opening(fe, &["legacy", "yaml"]);
            let legacy_mac = macro_opening(fe, &["legacy"]);
            let cut = at(fe, MOVED_SRC, "struct Hex64", 0);
            let seg = |opening, start, end, side| OpeningWrapSegment { opening, start, end, side };
            let session = RequalSession::with_nested_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                root,
                &[legacy_plain, yaml_plain, legacy_mac],
                &[
                    seg(legacy_plain, None, Some(cut), SplitSide::Retained),
                    seg(legacy_plain, Some(cut), None, SplitSide::Moved),
                    seg(yaml_plain, None, Some(cut), SplitSide::Retained),
                    seg(yaml_plain, Some(cut), None, SplitSide::Moved),
                    seg(legacy_mac, None, None, SplitSide::Retained),
                ],
                ast.symbols().intern("mason"),
                &[],
            )
            .unwrap_or_else(|e| panic!("compat={compat}: {e:?}"));
            let id = row_at(fe, MOVED_SRC, "REGISTER(legacy::yaml::^Hex64)", RefRole::Type);
            assert_eq!(
                ask(fe, &session, id, 2, "mason::yaml"),
                format!("{:?}", RequalReason::Landing(LandingReason::EarlierInExpansion)),
                "c{compat} opening in edited_openings must refuse EarlierInExpansion"
            );
        });
    }

    // --- Refused control 4: non-TU-scope opening (nested split `outer::legacy`) ---
    let non_tu_src = "\
#define REGISTER_INNER(T) namespace legacy { namespace yaml { template <> struct Trait<T> { static constexpr int flow = 1; }; } }
namespace outer {
namespace legacy {
namespace yaml {
template <class T> struct Trait { static constexpr int flow = 0; };
struct Hex64 { int v; };
}
}
REGISTER_INNER(outer::legacy::yaml::Hex64)
}
int main() { return !(outer::legacy::yaml::Trait<outer::legacy::yaml::Hex64>::flow == 1); }
";
    for compat in ["19", "22"] {
        Sources::new("", non_tu_src).check(compat, |fe| {
            let ast = fe.ast;
            let root = namespace(fe, &["outer", "legacy"]);
            let legacy_op = plain_opening(fe, &["outer", "legacy"]);
            let yaml_op = plain_opening(fe, &["outer", "legacy", "yaml"]);
            let cut = at(fe, non_tu_src, "struct Hex64", 0);
            let seg = |opening, start, end, side| OpeningWrapSegment { opening, start, end, side };
            let session = RequalSession::with_nested_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                root,
                &[legacy_op, yaml_op],
                &[
                    seg(legacy_op, None, Some(cut), SplitSide::Retained),
                    seg(legacy_op, Some(cut), None, SplitSide::Moved),
                    seg(yaml_op, None, Some(cut), SplitSide::Retained),
                    seg(yaml_op, Some(cut), None, SplitSide::Moved),
                ],
                ast.symbols().intern("mason"),
                &[],
            )
            .unwrap_or_else(|e| panic!("compat={compat}: {e:?}"));
            let id = row_at(
                fe,
                non_tu_src,
                "REGISTER_INNER(outer::legacy::yaml::^Hex64)",
                RefRole::Type,
            );
            assert_eq!(
                ask(fe, &session, id, 3, "outer::mason::yaml"),
                format!("{:?}", RequalReason::Landing(LandingReason::EarlierInExpansion)),
                "c{compat} non-TU opening must refuse EarlierInExpansion"
            );
        });
    }

    // --- Refused control 5: unrelated namespace opening at TU scope ---
    let unrelated_ns_src = "\
#define REGISTER_OTHER(T) namespace other { template <> struct OtherTrait<T> { static constexpr int flow = 1; }; }
namespace other { template <class T> struct OtherTrait { static constexpr int flow = 0; }; }
namespace legacy {
namespace yaml {
struct Keep { int v; };
struct Hex64 { int v; };
}
}
REGISTER_OTHER(legacy::yaml::Hex64)
int main() { return !(other::OtherTrait<legacy::yaml::Hex64>::flow == 1); }
";
    for compat in ["19", "22"] {
        Sources::new("", unrelated_ns_src).check(compat, |fe| {
            let session = split_legacy_yaml_at(fe, unrelated_ns_src, "struct Hex64")
                .unwrap_or_else(|e| panic!("compat={compat}: {e:?}"));
            let id =
                row_at(fe, unrelated_ns_src, "REGISTER_OTHER(legacy::yaml::^Hex64)", RefRole::Type);
            assert_eq!(
                ask(fe, &session, id, 2, "mason::yaml"),
                format!("{:?}", RequalReason::Landing(LandingReason::EarlierInExpansion)),
                "c{compat} unrelated namespace opening must refuse EarlierInExpansion"
            );
        });
    }

    // --- Refused control 6: opening not wholly inside one outermost invocation ---
    // Single-level half-macro root opening (closing `}` in file text) directly
    // exercises `!whole_in_exp(ns_def)` with zero ancestor iterations.
    let half_macro_root_src = "\
#define OPEN_ROOT_SPEC(T) namespace legacy { template <> struct RootTrait<T> { static constexpr int flow = 1; };
namespace legacy {
template <class T> struct RootTrait { static constexpr int flow = 0; };
namespace yaml {
struct Keep { int v; };
struct Hex64 { int v; };
}
}
OPEN_ROOT_SPEC(legacy::yaml::Hex64)
}
int main() { return !(legacy::RootTrait<legacy::yaml::Hex64>::flow == 1); }
";
    for compat in ["19", "22"] {
        Sources::new("", half_macro_root_src).check(compat, |fe| {
            let session = split_legacy_yaml_at(fe, half_macro_root_src, "struct Hex64")
                .unwrap_or_else(|e| panic!("compat={compat}: {e:?}"));
            let id = row_at(
                fe,
                half_macro_root_src,
                "OPEN_ROOT_SPEC(legacy::yaml::^Hex64)",
                RefRole::Type,
            );
            assert_eq!(
                ask(fe, &session, id, 2, "mason::yaml"),
                format!("{:?}", RequalReason::Landing(LandingReason::EarlierInExpansion)),
                "c{compat} single-level half-macro opening must refuse EarlierInExpansion"
            );
        });
    }

    let half_macro_src = "\
#define OPEN_AND_SPEC(T) namespace legacy { namespace yaml { template <> struct Trait<T> { static constexpr int flow = 1; };
namespace legacy {
namespace yaml {
template <class T> struct Trait { static constexpr int flow = 0; };
struct Hex64 { int v; };
}
}
OPEN_AND_SPEC(legacy::yaml::Hex64)
} }
int main() { return !(legacy::yaml::Trait<legacy::yaml::Hex64>::flow == 1); }
";
    for compat in ["19", "22"] {
        Sources::new("", half_macro_src).check(compat, |fe| {
            let session = split_legacy_yaml_at(fe, half_macro_src, "struct Hex64")
                .unwrap_or_else(|e| panic!("compat={compat}: {e:?}"));
            let id =
                row_at(fe, half_macro_src, "OPEN_AND_SPEC(legacy::yaml::^Hex64)", RefRole::Type);
            assert_eq!(
                ask(fe, &session, id, 2, "mason::yaml"),
                format!("{:?}", RequalReason::Landing(LandingReason::EarlierInExpansion)),
                "c{compat} half-macro opening must refuse EarlierInExpansion"
            );
        });
    }

    // --- Refused control 7: nested namespace name collides with unrooted leader ---
    let shadow_leader_src = "\
#define REGISTER(T) namespace legacy { namespace yaml { template <> struct Trait<T> { static constexpr int flow = 1; }; } }
namespace legacy {
namespace yaml {
template <class T> struct Trait { static constexpr int flow = 0; };
struct Hex64 { int v; };
}
}
REGISTER(yaml::Hex64)
int main() { return !(legacy::yaml::Trait<legacy::yaml::Hex64>::flow == 1); }
";
    for compat in ["19", "22"] {
        Sources::new("", shadow_leader_src).check(compat, |fe| {
            let session = split_legacy_yaml_at(fe, shadow_leader_src, "struct Hex64")
                .unwrap_or_else(|e| panic!("compat={compat}: {e:?}"));
            let id = row_at(fe, shadow_leader_src, "REGISTER(yaml::^Hex64)", RefRole::Type);
            assert_eq!(
                ask(fe, &session, id, 1, "mason::yaml"),
                format!("{:?}", RequalReason::Landing(LandingReason::EarlierInExpansion)),
                "c{compat} unrooted leader colliding with nested opening must refuse EarlierInExpansion"
            );
        });
    }

    // --- Refused control 8: ancestor opening outside the macro invocation ---
    let ancestor_outside_src = "\
#define REG_YAML(T) namespace yaml { template <> struct Trait<T> { static constexpr int flow = 1; }; }
namespace legacy {
namespace yaml {
template <class T> struct Trait { static constexpr int flow = 0; };
struct Hex64 { int v; };
}
}
namespace legacy {
REG_YAML(legacy::yaml::Hex64)
}
int main() { return !(legacy::yaml::Trait<legacy::yaml::Hex64>::flow == 1); }
";
    for compat in ["19", "22"] {
        Sources::new("", ancestor_outside_src).check(compat, |fe| {
            let session = split_legacy_yaml_at(fe, ancestor_outside_src, "struct Hex64")
                .unwrap_or_else(|e| panic!("compat={compat}: {e:?}"));
            let id =
                row_at(fe, ancestor_outside_src, "REG_YAML(legacy::yaml::^Hex64)", RefRole::Type);
            assert_eq!(
                ask(fe, &session, id, 2, "mason::yaml"),
                format!("{:?}", RequalReason::Landing(LandingReason::EarlierInExpansion)),
                "c{compat} ancestor outside macro invocation must refuse EarlierInExpansion"
            );
        });
    }

    // --- Refused control 9: inline ancestor namespace inside the macro invocation ---
    let inline_anc_src = "\
#define REG_INLINE_ANC(T) namespace legacy { inline namespace v1 { namespace yaml { template <> struct Trait<T> { static constexpr int flow = 1; }; } } }
namespace legacy {
inline namespace v1 {
namespace yaml {
template <class T> struct Trait { static constexpr int flow = 0; };
struct Hex64 { int v; };
}
}
}
REG_INLINE_ANC(legacy::yaml::Hex64)
int main() { return !(legacy::yaml::Trait<legacy::yaml::Hex64>::flow == 1); }
";
    for compat in ["19", "22"] {
        Sources::new("", inline_anc_src).check(compat, |fe| {
            let ast = fe.ast;
            let root = namespace(fe, &["legacy"]);
            let legacy_op = plain_opening(fe, &["legacy"]);
            let v1_op = plain_opening(fe, &["legacy", "v1"]);
            let yaml_op = plain_opening(fe, &["legacy", "v1", "yaml"]);
            let cut = at(fe, inline_anc_src, "struct Hex64", 0);
            let seg = |opening, start, end, side| OpeningWrapSegment { opening, start, end, side };
            let session = RequalSession::with_nested_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                root,
                &[legacy_op, v1_op, yaml_op],
                &[
                    seg(legacy_op, None, Some(cut), SplitSide::Retained),
                    seg(legacy_op, Some(cut), None, SplitSide::Moved),
                    seg(v1_op, None, Some(cut), SplitSide::Retained),
                    seg(v1_op, Some(cut), None, SplitSide::Moved),
                    seg(yaml_op, None, Some(cut), SplitSide::Retained),
                    seg(yaml_op, Some(cut), None, SplitSide::Moved),
                ],
                ast.symbols().intern("mason"),
                &[],
            )
            .unwrap_or_else(|e| panic!("compat={compat}: {e:?}"));
            let id =
                row_at(fe, inline_anc_src, "REG_INLINE_ANC(legacy::yaml::^Hex64)", RefRole::Type);
            assert_eq!(
                ask(fe, &session, id, 2, "mason::yaml"),
                format!("{:?}", RequalReason::Landing(LandingReason::EarlierInExpansion)),
                "c{compat} inline ancestor inside macro invocation must refuse EarlierInExpansion"
            );
        });
    }

    // --- Refused control 10: unnamed ancestor namespace inside the macro invocation ---
    let anon_anc_src = "\
#define REG_ANON_ANC(T) namespace legacy { namespace { namespace yaml { template <> struct AnonTrait<T> { static constexpr int flow = 1; }; } } }
namespace legacy {
namespace yaml {
struct Keep { int v; };
struct Hex64 { int v; };
}
namespace {
namespace yaml {
template <class T> struct AnonTrait { static constexpr int flow = 0; };
}
}
}
REG_ANON_ANC(legacy::yaml::Hex64)
int main() { return !(legacy::yaml::Hex64{1}.v == 1); }
";
    for compat in ["19", "22"] {
        Sources::new("", anon_anc_src).check(compat, |fe| {
            let session = split_legacy_yaml_at(fe, anon_anc_src, "struct Hex64")
                .unwrap_or_else(|e| panic!("compat={compat}: {e:?}"));
            let id = row_at(fe, anon_anc_src, "REG_ANON_ANC(legacy::yaml::^Hex64)", RefRole::Type);
            assert_eq!(
                ask(fe, &session, id, 2, "mason::yaml"),
                format!("{:?}", RequalReason::Landing(LandingReason::EarlierInExpansion)),
                "c{compat} unnamed ancestor inside macro invocation must refuse EarlierInExpansion"
            );
        });
    }
}

/// Function-template explicit specialization (`[temp.expl.spec]`),
/// variable-template explicit specialization (`[temp.expl.spec]`), and
/// explicit instantiation (`[temp.explicit]`) moved to the opposite side from
/// their retained primary must all refuse kept direct lookup (`=`) with
/// `QualifierUnstable`.
#[test]
fn wp5378_split_function_var_and_explicit_instantiation_refuse() {
    let fn_spec_src = "\
namespace legacy { namespace yaml {
  template <class T> int f() { return 0; }
  struct Keep { int v; };
  template <> int f<int>() { return 1; }
} }
int main() { return !(legacy::yaml::f<int>() == 1); }
";
    let var_spec_src = "\
namespace legacy { namespace yaml {
  template <class T> constexpr int v = 0;
  struct Keep { int v; };
  template <> constexpr int v<int> = 1;
} }
int main() { return !(legacy::yaml::v<int> == 1); }
";
    let expl_inst_src = "\
namespace legacy { namespace yaml {
  template <class T> struct Trait { static constexpr int flow = 1; };
  struct Keep { int v; };
  template struct Trait<long>;
} }
int main() { return !(legacy::yaml::Trait<long>::flow == 1); }
";
    for compat in ["19", "22"] {
        Sources::new("", fn_spec_src).check(compat, |fe| {
            let session = split_legacy_yaml_at(fe, fn_spec_src, "struct Keep")
                .unwrap_or_else(|e| panic!("c{compat} fn_spec: {e:?}"));
            let id = row_at(fe, fn_spec_src, "legacy::yaml::^f<int>()", RefRole::Expr);
            assert_eq!(
                ask(fe, &session, id, 2, "="),
                "QualifierUnstable",
                "c{compat} split function-template explicit specialization must refuse"
            );
        });
        Sources::new("", var_spec_src).check(compat, |fe| {
            let session = split_legacy_yaml_at(fe, var_spec_src, "struct Keep")
                .unwrap_or_else(|e| panic!("c{compat} var_spec: {e:?}"));
            let id = row_at(fe, var_spec_src, "legacy::yaml::^v<int>", RefRole::Expr);
            assert_eq!(
                ask(fe, &session, id, 2, "="),
                "QualifierUnstable",
                "c{compat} split variable-template explicit specialization must refuse"
            );
        });
        Sources::new("", expl_inst_src).check(compat, |fe| {
            let session = split_legacy_yaml_at(fe, expl_inst_src, "struct Keep")
                .unwrap_or_else(|e| panic!("c{compat} expl_inst: {e:?}"));
            let id = row_at(fe, expl_inst_src, "legacy::yaml::^Trait<long>::flow", RefRole::Nns);
            assert_eq!(
                ask(fe, &session, id, 2, "="),
                "QualifierUnstable",
                "c{compat} split explicit instantiation must refuse"
            );
        });
    }
}

/// Many retained explicit specializations queried repeatedly through the
/// memoized template-specialization owner check (`OpeningSplit`) all certify
/// unchanged (`=`).
#[test]
fn wp5378_many_retained_specializations_certify_same() {
    use std::fmt::Write as _;
    let n = 16usize;
    let mut src = String::from(
        "namespace legacy { namespace yaml {\n  template <class T> struct Trait { static constexpr int flow = 0; };\n",
    );
    for i in 0..n {
        let _ = writeln!(src, "  struct S{i} {{ int v; }};");
        let _ = writeln!(
            src,
            "  template <> struct Trait<S{i}> {{ static constexpr int flow = {i}; }};"
        );
    }
    src.push_str("  struct Keep { int v; };\n} }\nint main() {\n  int s = 0;\n");
    for i in 0..n {
        let _ = writeln!(src, "  s += legacy::yaml::Trait<legacy::yaml::S{i}>::flow;");
    }
    src.push_str("  return !(s == 120);\n}\n");

    for compat in ["19", "22"] {
        Sources::new("", &src).check(compat, |fe| {
            let session = split_legacy_yaml_at(fe, &src, "struct Keep")
                .unwrap_or_else(|e| panic!("c{compat}: {e:?}"));
            let mut checked = 0usize;
            for (id, row) in fe.ast.written_refs.iter() {
                if row.role == RefRole::Nns
                    && fe.ast.written_refs.get(id).range.lo.is_file()
                    && ask(fe, &session, id, 0, "=") == "ok "
                {
                    checked += 1;
                }
            }
            assert!(checked >= n, "c{compat}: expected >= {n} certified Nns rows, got {checked}");
        });
    }
}

/// Class-template explicit instantiation declaration (`extern template`,
/// `[temp.explicit]/2`) moved to the opposite side from its retained primary
/// refuses kept direct lookup (`=`) with `QualifierUnstable`.
#[test]
fn wp5378_extern_template_class_split_refuses() {
    let src = "\
namespace legacy { namespace yaml {
  template <class T> struct Trait { static constexpr int flow = 1; };
  struct Keep { int v; };
  extern template struct Trait<long>;
} }
int main() { return !(legacy::yaml::Trait<long>::flow == 1); }
";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let session = split_legacy_yaml_at(fe, src, "struct Keep")
                .unwrap_or_else(|e| panic!("c{compat}: {e:?}"));
            let id = row_at(fe, src, "legacy::yaml::^Trait<long>::flow", RefRole::Nns);
            assert_eq!(
                ask(fe, &session, id, 0, "="),
                "QualifierUnstable",
                "c{compat} split class extern template must refuse"
            );
        });
    }
}

/// Function-template explicit instantiation declaration (`extern template`,
/// `[temp.explicit]/2`) moved to the opposite side from its retained primary
/// refuses kept direct lookup (`=`) with `QualifierUnstable`.
#[test]
fn wp5378_extern_template_function_split_refuses() {
    let src = "\
namespace legacy { namespace yaml {
  template <class T> int f() { return 1; }
  struct Keep { int v; };
  extern template int f<long>();
} }
int main() { return !(legacy::yaml::f<long>() == 1); }
";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let session = split_legacy_yaml_at(fe, src, "struct Keep")
                .unwrap_or_else(|e| panic!("c{compat}: {e:?}"));
            let id = row_at(fe, src, "legacy::yaml::^f<long>()", RefRole::Expr);
            assert_eq!(
                ask(fe, &session, id, 0, "="),
                "QualifierUnstable",
                "c{compat} split function extern template must refuse"
            );
        });
    }
}

/// Variable-template explicit instantiation declaration (`extern template`,
/// `[temp.explicit]/2`) moved to the opposite side from its retained primary
/// refuses kept direct lookup (`=`) with `QualifierUnstable`.
#[test]
fn wp5378_extern_template_variable_split_refuses() {
    let src = "\
namespace legacy { namespace yaml {
  template <class T> int v = 1;
  struct Keep { int v; };
  extern template int v<long>;
} }
int main() { return !(legacy::yaml::v<long> == 1); }
";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let session = split_legacy_yaml_at(fe, src, "struct Keep")
                .unwrap_or_else(|e| panic!("c{compat}: {e:?}"));
            let id = row_at(fe, src, "legacy::yaml::^v<long>", RefRole::Expr);
            assert_eq!(
                ask(fe, &session, id, 0, "="),
                "QualifierUnstable",
                "c{compat} split variable extern template must refuse"
            );
        });
    }
}
