//! WP-5426: a moving out-of-line function template whose body holds a
//! dependent operator expression or a dependent unqualified call certifies
//! under a split session when the dependent-site check (WP-5250), whose
//! definition lookup starts from the projected owner, neither loses nor
//! gains a candidate (`[temp.dep.candidate]/1`, `[temp.res.general]/1`,
//! `[basic.lookup.unqual]`, `[namespace.memdef]/2`).

use kiln_ast::ns_lookup::NsRef;
use kiln_driver::{
    DependentLost, DependentSiteRefusal, MemberDeclaratorEdit, MemberDeclaratorForm,
    OpeningWrapSegment, SplitDirectivePair, SplitGuardedImport, SplitSide, TemplateIdObserver,
    dependent_site_admissible, projected_respell_target, respell_admissible,
    respell_admissible_projected, respell_namespace_declarator_admissible,
};
use kiln_source::Loc;

use super::member::clang;
use super::*;

use MemberDeclaratorForm::{ParenthesizedRooted, TrailingReturn, Unrooted};
use RequalReason as R;

const GUARD: u64 = 0x5426_0001;

/// The reported shape, reduced from real code: `T` before a relative
/// declarator-id and `x + x`, a dependent operator expression, in the body.
const REPRO: &str = "\
namespace legacy { namespace detail { template <class T> T twice(T); struct Stayer { int s(); }; } }
using namespace legacy;
template <class T> T detail::twice(T x) { return x + x; }
int main() { return detail::twice(0); }
";

/// The repro after the split and the respelling of both `detail::` rows;
/// `DEF` is the respelled definition and `IMPORT` the guarded import.
const REPRO_EDITED: &str = "\
namespace legacy { namespace detail { struct Stayer { int s(); }; } }
namespace acme { namespace detail { template <class T> T twice(T); } }
using namespace ::legacy;
DEF
IMPORT
int main() { return acme::detail::twice(0); }
";

/// The controls of the report on one unit: a fully qualified template
/// declarator (two components replaced), a relative non-template, and two
/// relative templates whose return types are not a template parameter.
const CONTROLS: &str = "\
namespace legacy { namespace detail {
struct R { int v; };
template <class T> T twice(T);
R make();
template <class T> int count(T);
template <class T> R wrap(T);
struct Stayer { int s(); };
} }
using namespace legacy;
template <class T> T legacy::detail::twice(T x) { return x + x; }
detail::R detail::make() { return {1}; }
template <class T> int detail::count(T x) { return 0; }
template <class T> detail::R detail::wrap(T x) { return {0}; }
int main() { return detail::twice(0) + detail::make().v - 1 + detail::count(0) + detail::wrap(0).v; }
";

/// `operator+` for `G` stays in `legacy::detail`: definition lookup from
/// `acme::detail` no longer finds it, and ADL for `G` searches only the
/// global namespace.
const LOST_OPERATOR: &str = "\
struct G { int v; };
namespace legacy { namespace detail {
template <class T> T twice(T);
struct Stayer { int s(); };
inline G operator+(G a, G b) { return {a.v + b.v}; }
} }
using namespace legacy;
template <class T> T detail::twice(T x) { return x + x; }
int main() { return detail::twice(G{0}).v; }
";

const LOST_OPERATOR_EDITED: &str = "\
struct G { int v; };
namespace legacy { namespace detail {
struct Stayer { int s(); };
inline G operator+(G a, G b) { return {a.v + b.v}; }
} }
namespace acme { namespace detail { template <class T> T twice(T); } }
using namespace ::legacy;
template <class T> T acme::detail::twice(T x) { return x + x; }
int main() { return acme::detail::twice(G{0}).v; }
";

/// The same `operator+` moving with `twice`.
const KEPT_OPERATOR: &str = "\
struct G { int v; };
namespace legacy { namespace detail {
template <class T> T twice(T);
inline G operator+(G a, G b) { return {a.v + b.v}; }
struct Stayer { int s(); };
} }
using namespace legacy;
template <class T> T detail::twice(T x) { return x + x; }
int main() { return detail::twice(G{0}).v; }
";

const KEPT_OPERATOR_EDITED: &str = "\
struct G { int v; };
namespace legacy { namespace detail { struct Stayer { int s(); }; } }
namespace acme { namespace detail {
template <class T> T twice(T);
inline G operator+(G a, G b) { return {a.v + b.v}; }
} }
using namespace ::legacy;
template <class T> T acme::detail::twice(T x) { return x + x; }
int main() { return acme::detail::twice(G{0}).v; }
";

/// A dependent unqualified call whose only candidate stays behind.
const LOST_CALL: &str = "\
namespace legacy { namespace detail {
template <class T> T twice(T);
struct Stayer { int s(); };
inline int helper(int x) { return x + x; }
} }
using namespace legacy;
template <class T> T detail::twice(T x) { return helper(x); }
int main() { return detail::twice(0); }
";

const LOST_CALL_EDITED: &str = "\
namespace legacy { namespace detail {
struct Stayer { int s(); };
inline int helper(int x) { return x + x; }
} }
namespace acme { namespace detail { template <class T> T twice(T); } }
using namespace ::legacy;
template <class T> T acme::detail::twice(T x) { return helper(x); }
int main() { return acme::detail::twice(0); }
";

/// The same call whose candidate moves with `twice`.
const KEPT_CALL: &str = "\
namespace legacy { namespace detail {
template <class T> T twice(T);
inline int helper(int x) { return x + x; }
struct Stayer { int s(); };
} }
using namespace legacy;
template <class T> T detail::twice(T x) { return helper(x); }
int main() { return detail::twice(0); }
";

/// `twice` declared on both sides of the cut: the declarator would name two
/// namespaces' templates (`[dcl.meaning.general]/2`).
const SPLIT_REDECL: &str = "\
namespace legacy { namespace detail {
template <class T> T twice(T);
struct Stayer { int s(); };
template <class T> T twice(T);
} }
using namespace legacy;
template <class T> T detail::twice(T x) { return x + x; }
int main() { return detail::twice(0); }
";

/// A dependent call whose definition-context set loses an overload that is
/// not selected in this unit: `helper(long)` stays behind while `twice`
/// and `helper(int)` move. The recorded `twice(0)` selection survives, so
/// the dependent-site check answers `Ok` with a non-empty lost set; a
/// `twice(0L)` elsewhere would rebind from `helper(long)` to `helper(int)`.
const LOST_UNSELECTED: &str = "\
namespace legacy { namespace detail { template <class T> T twice(T); inline int helper(int) { return 0; } struct Stayer { int s(); }; inline long helper(long) { return 1; } } }
using namespace legacy;
template <class T> T detail::twice(T x) { return helper(x); }
int main() { return detail::twice(0); }
";

/// `LOST_UNSELECTED` with a `twice(0L)` call: returns 1.
const LOST_UNSELECTED_LONG: &str = "\
namespace legacy { namespace detail { template <class T> T twice(T); inline int helper(int) { return 0; } struct Stayer { int s(); }; inline long helper(long) { return 1; } } }
using namespace legacy;
template <class T> T detail::twice(T x) { return helper(x); }
int main() { return int(detail::twice(0L)); }
";

/// The same program after the split and the unrooted respelling: returns 0.
const LOST_UNSELECTED_LONG_EDITED: &str = "\
namespace legacy { namespace detail { struct Stayer { int s(); }; inline long helper(long) { return 1; } } }
namespace acme { namespace detail { template <class T> T twice(T); inline int helper(int) { return 0; } } }
using namespace ::legacy;
template <class T> T acme::detail::twice(T x) { return helper(x); }
int main() { return int(acme::detail::twice(0L)); }
";

/// Compiles and runs `program` with `clang++-<compat>`; `None` when the
/// compiler is missing.
fn clang_exit_code(sources: &Sources, compat: &str, program: &str) -> Option<i32> {
    let path = sources.0.join("exit_code.cpp");
    std::fs::write(&path, program).unwrap();
    let exe = path.with_extension("run");
    let compiler = format!("clang++-{compat}");
    let output = match std::process::Command::new(&compiler)
        .arg("-std=c++2c")
        .arg(&path)
        .arg("-o")
        .arg(&exe)
        .output()
    {
        Ok(output) => output,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("skipping oracle {compiler}: {err}");
            return None;
        }
        Err(err) => panic!("could not run {compiler}: {err}"),
    };
    assert!(
        output.status.success(),
        "{compiler}: {}\n{program}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::process::Command::new(exe).status().unwrap().code()
}

/// Runs `check` on `main.cpp` of `sources`, with substitution keys when
/// `keys` is set (the dependent-site evidence, WP-5250).
fn check_unit(
    sources: &Sources,
    compat: &str,
    keys: bool,
    check: impl FnOnce(&FrontEnd<'_, '_>) + Send,
) {
    let path = sources.0.join("main.cpp");
    let args = vec![
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_string_lossy().into_owned(),
    ];
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.written_ref_keys = keys;
    opts.decl_extents = true;
    opts.pp_record = true;
    opts.token_table = true;
    opts.record_lookups = true;
    let report = run_front_end("kiln++", &args, opts, |fe| check(fe)).unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
    assert!(report.value.is_some());
}

fn loc(fe: &FrontEnd<'_, '_>, src: &str, needle: &str) -> Loc {
    let offset = src.find(needle).unwrap_or_else(|| panic!("missing {needle:?}"));
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap())
}

fn directive(fe: &FrontEnd<'_, '_>, src: &str) -> DeclId {
    let at = loc(fe, src, "legacy;");
    let id = fe
        .ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.range.lo == at && r.role == RefRole::UsingDirective).then_some(id))
        .expect("`using namespace legacy;` row");
    fe.ast.written_refs.get(id).enclosing.unwrap()
}

/// The split of the report: everything in `legacy::detail` before
/// `struct Stayer` moves to `acme::detail` (a wrap segment on each opening),
/// the rest stays, and the TU directive `using namespace legacy;` is paired
/// (retained `::legacy`, guarded by an import of `::acme` before `int main`
/// when `guarded`).
fn with_session(
    fe: &FrontEnd<'_, '_>,
    src: &str,
    guarded: bool,
    check: impl FnOnce(&RequalSession<'_, '_>),
) {
    let sym = |s| fe.ast.symbols().intern(s);
    let outer = opening(fe, "main.cpp", "legacy");
    let inner = opening(fe, "main.cpp", "detail");
    let cut = loc(fe, src, "struct Stayer");
    let segments = [outer, inner].map(|opening| {
        [
            OpeningWrapSegment { opening, start: None, end: Some(cut), side: SplitSide::Moved },
            OpeningWrapSegment { opening, start: Some(cut), end: None, side: SplitSide::Retained },
        ]
    });
    let retained = [sym("legacy")];
    let acme = [sym("acme")];
    let pair = SplitDirectivePair {
        retained_directive: directive(fe, src),
        retained: &retained,
        guard: guarded.then(|| SplitGuardedImport {
            at: loc(fe, src, "int main"),
            target: &acme,
            id: GUARD,
        }),
    };
    let session = RequalSession::with_split_directive_pairs(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        (&[outer], segments.as_flattened()),
        sym("acme"),
        &[],
        &[pair],
    )
    .unwrap_or_else(|e| panic!("split session (guarded={guarded}): {e:?}"));
    check(&session);
}

/// `src` with the declarator-id of `edit` respelled: its namespace prefix,
/// then the written components after the first `replaced`, then the name,
/// with a leading `::` and parentheses for the parenthesized form.
fn respelled(
    fe: &FrontEnd<'_, '_>,
    src: &str,
    edit: &MemberDeclaratorEdit,
    replaced: usize,
    form: MemberDeclaratorForm,
) -> String {
    let (_, lo) = fe.sm.offset_of(edit.declarator_id.lo).unwrap();
    let (_, hi) = fe.sm.offset_of(edit.declarator_id.hi).unwrap();
    let (lo, hi) = (lo as usize, hi as usize);
    let written: Vec<_> = src[lo..hi].split("::").collect();
    let parts: Vec<_> = edit
        .namespace_prefix
        .iter()
        .map(|&s| fe.ast.symbols().as_str(s))
        .chain(written[replaced..].iter().copied())
        .collect();
    let id = parts.join("::");
    let id = if form == ParenthesizedRooted { format!("(::{id})") } else { id };
    format!("{}{id}{}", &src[..lo], &src[hi..])
}

/// Certifies `declarator` in `src` replacing `replaced` components, in
/// every form the report names, and returns the respelled sources for the
/// unrooted and parenthesized rooted forms.
fn certified(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    src: &str,
    declarator: &str,
    replaced: u8,
) -> [String; 2] {
    let ast = fe.ast;
    let acme_detail = ["acme", "detail"].map(|s| ast.symbols().intern(s)).to_vec();
    let row = row(fe, src, declarator);
    let target = projected_respell_target(session, row, replaced).unwrap();
    assert!(matches!(target, NsRef::New(_)), "{declarator}: {target:?}");
    assert_eq!(respell_admissible(session, row, replaced, target, false), Ok(acme_detail.clone()));
    [Unrooted, ParenthesizedRooted].map(|form| {
        let edit = respell_namespace_declarator_admissible(session, row, replaced, target, form)
            .unwrap_or_else(|e| panic!("{declarator}, {form:?}: {e:?}"));
        assert_eq!(edit.namespace_prefix, acme_detail, "{declarator}, {form:?}");
        assert_eq!(edit.unchanged, None);
        respelled(fe, src, &edit, replaced.into(), form)
    })
}

/// The dependent-site answer for the dependent operator or call in the body
/// of the `twice` definition, under both template-id observers.
fn body_site(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    src: &str,
) -> Result<DependentLost, DependentSiteRefusal> {
    let head = "T detail::twice(T x) { return ";
    let body = src.find(head).unwrap() + head.len();
    let (needle, role) = if src[body..].starts_with("helper") {
        (body, RefRole::Expr)
    } else {
        (body + src[body..].find('+').unwrap(), RefRole::Operator)
    };
    let at = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(needle).unwrap());
    let site = fe
        .ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.range.lo == at && r.role == role).then_some(id))
        .unwrap_or_else(|| panic!("no {role:?} row in the body"));
    let [c17, c20] = [TemplateIdObserver::CXX17, TemplateIdObserver::CXX20]
        .map(|observer| dependent_site_admissible(session, site, observer));
    assert_eq!(c17, c20);
    c20
}

/// Every query on `declarator` refuses with `reason`.
fn refused(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    src: &str,
    declarator: &str,
    reason: RequalReason,
) {
    let row = row(fe, src, declarator);
    let target = projected_respell_target(session, row, 1).unwrap();
    assert_eq!(respell_admissible(session, row, 1, target, false), Err(reason), "{declarator}");
    for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
        assert_eq!(
            respell_namespace_declarator_admissible(session, row, 1, target, form),
            Err(reason),
            "{declarator}, {form:?}"
        );
    }
}

/// (a) The repro certifies `template <class T> T acme::detail::twice(T x)`
/// and `template <class T> T (::acme::detail::twice)(T x)` with and without
/// the guarded import, and both respelled programs compile and run. The
/// rooted form without parentheses glues onto `T`; the trailing return form
/// stays refused because the moved return type is a template parameter
/// (`TrailingReturnLookup`, outside this package).
#[test]
fn dependent_operator_in_moving_template_body_certifies() {
    let sources = Sources::new("", REPRO);
    for compat in ["19", "22"] {
        check_unit(&sources, compat, true, |fe| {
            for guarded in [true, false] {
                with_session(fe, REPRO, guarded, |session| {
                    let [unrooted, paren] = certified(fe, session, REPRO, "T detail::twice", 1);
                    assert!(
                        unrooted.contains("template <class T> T acme::detail::twice(T x) {"),
                        "{unrooted}"
                    );
                    assert!(
                        paren.contains("template <class T> T (::acme::detail::twice)(T x) {"),
                        "{paren}"
                    );
                    assert!(body_site(fe, session, REPRO).unwrap().is_empty());
                    let row = row(fe, REPRO, "T detail::twice");
                    let target = projected_respell_target(session, row, 1).unwrap();
                    assert_eq!(
                        respell_admissible(session, row, 1, target, true),
                        Err(R::QualifierGlues)
                    );
                    assert_eq!(
                        respell_namespace_declarator_admissible(
                            session,
                            row,
                            1,
                            target,
                            TrailingReturn
                        )
                        .map(|_| ()),
                        Err(R::TrailingReturnLookup)
                    );
                });
            }
        });
        for def in [
            "template <class T> T acme::detail::twice(T x) { return x + x; }",
            "template <class T> T (::acme::detail::twice)(T x) { return x + x; }",
        ] {
            for import in ["namespace acme {} using namespace ::acme;", ""] {
                let program = REPRO_EDITED.replace("DEF", def).replace("IMPORT", import);
                clang(&sources, compat, &program, None);
            }
        }
    }
}

/// (b) Without substitution keys the dependent-site check has no evidence,
/// so the repro keeps its refusal.
#[test]
fn dependent_operator_without_keys_stays_refused() {
    let sources = Sources::new("", REPRO);
    for compat in ["19", "22"] {
        check_unit(&sources, compat, false, |fe| {
            with_session(fe, REPRO, true, |session| {
                refused(fe, session, REPRO, "T detail::twice", R::QualifierUnstable);
            });
        });
    }
}

/// (c) The four controls of the report stay certified on one unit.
#[test]
fn report_controls_stay_certified() {
    let sources = Sources::new("", CONTROLS);
    for compat in ["19", "22"] {
        for keys in [true, false] {
            check_unit(&sources, compat, keys, |fe| {
                for guarded in [true, false] {
                    with_session(fe, CONTROLS, guarded, |session| {
                        for (declarator, spelled) in [
                            ("detail::R detail::make", "detail::R acme::detail::make() {"),
                            ("int detail::count", "int acme::detail::count(T x) {"),
                            ("detail::R detail::wrap", "detail::R acme::detail::wrap(T x) {"),
                        ] {
                            let [unrooted, _] = certified(fe, session, CONTROLS, declarator, 1);
                            assert!(unrooted.contains(spelled), "{unrooted}");
                        }
                        let count = row(fe, CONTROLS, "int detail::count");
                        let target = projected_respell_target(session, count, 1).unwrap();
                        let acme_detail =
                            ["acme", "detail"].map(|s| fe.ast.symbols().intern(s)).to_vec();
                        assert_eq!(
                            respell_admissible(session, count, 1, target, true),
                            Ok(acme_detail)
                        );
                        // The fully qualified twice has the repro's body, so
                        // it needs the dependent-site evidence too.
                        if keys {
                            let [unrooted, _] =
                                certified(fe, session, CONTROLS, "T legacy::detail::twice", 2);
                            assert!(
                                unrooted.contains("template <class T> T acme::detail::twice(T x)"),
                                "{unrooted}"
                            );
                        }
                    });
                }
            });
        }
    }
}

/// (d) Negative twins: a definition-context candidate that stays behind
/// (an `operator+` or a named callee) keeps the refusal, and the edited
/// programs show the lost binding. Their twins with the candidate moving
/// along certify. A redeclaration on both sides of the cut stays refused.
#[test]
fn lost_definition_candidates_and_split_redeclarations_stay_refused() {
    for compat in ["19", "22"] {
        for (src, edited, diagnostic) in [
            (LOST_OPERATOR, LOST_OPERATOR_EDITED, "invalid operands"),
            (LOST_CALL, LOST_CALL_EDITED, "helper"),
        ] {
            let sources = Sources::new("", src);
            check_unit(&sources, compat, true, |fe| {
                for guarded in [true, false] {
                    with_session(fe, src, guarded, |session| {
                        refused(fe, session, src, "T detail::twice", R::QualifierUnstable);
                        // The remaining refusal: the dependent site loses
                        // its selected definition-context candidate.
                        let site = body_site(fe, session, src);
                        assert!(
                            matches!(site, Err(DependentSiteRefusal::SelectedLost { .. })),
                            "{site:?}"
                        );
                    });
                }
            });
            clang(&sources, compat, src, None);
            clang(&sources, compat, edited, Some(diagnostic));
        }
        for (src, edited) in [(KEPT_OPERATOR, Some(KEPT_OPERATOR_EDITED)), (KEPT_CALL, None)] {
            let sources = Sources::new("", src);
            check_unit(&sources, compat, true, |fe| {
                for guarded in [true, false] {
                    with_session(fe, src, guarded, |session| {
                        let [unrooted, _] = certified(fe, session, src, "T detail::twice", 1);
                        assert!(body_site(fe, session, src).unwrap().is_empty());
                        assert!(unrooted.contains("T acme::detail::twice(T x) {"), "{unrooted}");
                    });
                }
            });
            if let Some(edited) = edited {
                clang(&sources, compat, edited, None);
            }
        }
        let sources = Sources::new("", SPLIT_REDECL);
        check_unit(&sources, compat, true, |fe| {
            for guarded in [true, false] {
                with_session(fe, SPLIT_REDECL, guarded, |session| {
                    let row = row(fe, SPLIT_REDECL, "T detail::twice");
                    assert_eq!(
                        projected_respell_target(session, row, 1),
                        Err(R::QualifierUnstable)
                    );
                    assert_eq!(
                        respell_admissible_projected(session, row, 1, false),
                        Err(R::QualifierUnstable)
                    );
                });
            }
        });
    }
}

/// (e) r1 F1: the dependent-site check answers `Ok` but loses the
/// unselected `helper(long)` from the definition-context set. The lost set
/// alone keeps the declarator refused: a `twice(0L)` call returns 1 as
/// written and 0 after the edit.
#[test]
fn unselected_lost_definition_candidate_stays_refused() {
    let sources = Sources::new("", LOST_UNSELECTED);
    for compat in ["19", "22"] {
        check_unit(&sources, compat, true, |fe| {
            let helper_long = loc(fe, LOST_UNSELECTED, "helper(long)");
            for guarded in [true, false] {
                with_session(fe, LOST_UNSELECTED, guarded, |session| {
                    // Both observers agree (checked in `body_site`).
                    let lost = body_site(fe, session, LOST_UNSELECTED)
                        .unwrap_or_else(|e| panic!("guarded={guarded}: {e:?}"));
                    assert!(lost.adl.is_empty(), "{lost:?}");
                    let [only] = lost.definition.as_slice() else {
                        panic!("expected one lost definition candidate: {lost:?}");
                    };
                    assert_eq!(
                        only.name.as_ident().map(|s| fe.ast.symbols().as_str(s)),
                        Some("helper")
                    );
                    assert_eq!(fe.ast.decls.get(only.decl).loc(), helper_long, "{lost:?}");
                    refused(fe, session, LOST_UNSELECTED, "T detail::twice", R::QualifierUnstable);
                });
            }
        });
        if let Some(code) = clang_exit_code(&sources, compat, LOST_UNSELECTED_LONG) {
            assert_eq!(code, 1, "clang++-{compat} as written");
            assert_eq!(
                clang_exit_code(&sources, compat, LOST_UNSELECTED_LONG_EDITED),
                Some(0),
                "clang++-{compat} edited"
            );
        }
    }
}
