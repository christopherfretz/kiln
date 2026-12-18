//! WP-5432: client respellings of WRITTEN using-directives in a namespace
//! split. Reduced from real code: a refactoring client moves everything of
//! `legacy` but `stays` to the new root `acme`, retargets a header's
//! `using namespace legacy;` (every name found through it moves) to
//! `using namespace ::acme;`, and writes the includer's own directive as a
//! pair (`using namespace ::legacy;` plus a guarded `using namespace
//! ::acme;`). Before WP-5432 the header directive's text dangled and every
//! later lookup that could reach it was unanswerable. [namespace.udir],
//! [namespace.def], [basic.lookup.unqual], [basic.lookup.argdep],
//! [basic.lookup.qual].

use kiln_ast::ns_lookup::{SplitDirectiveRespellingConflict, SplitSegment};
use kiln_driver::{
    OpeningWrapSegment, PlacementOptions, SplitDirectivePair, SplitDirectiveRespelling,
    SplitGuardedImport, SplitSegmentRefusal, SplitSide, projected_respell_target,
    respell_admissible, respell_admissible_written,
};
use kiln_source::symbol::Symbol;
use kiln_source::{FileId, Loc};

use super::member::clang;
use super::*;

use SplitDirectiveRespellingConflict as C;

const KB: &str = "namespace legacy { struct APInt { int v; }; constexpr bool operator==(unsigned long, const APInt& a) { return a.v == 1; } }\n";
const KBTEST: &str = "#include \"kb.h\"\nnamespace { using namespace legacy; constexpr bool f(APInt a) { return 1ul == a; } }\n";
const LATE: &str = "namespace legacy { constexpr int stays() { return 2; } }\n";
const USE: &str = "#include \"kbtest.h\"\n#include \"late.h\"\nusing namespace legacy;\nint main() { return f(APInt{1}) && legacy::stays() == 2 ? 0 : 1; }\n";

/// The unit `main` with headers `files`, checked under clang 19 and 22
/// compatibility.
fn unit(files: &[(&str, &str)], main: &str, check: impl Fn(&FrontEnd<'_, '_>) + Send + Sync) {
    let sources = Sources::new("", main);
    for (name, text) in files {
        std::fs::write(sources.0.join(name), text).unwrap();
    }
    for compat in ["19", "22"] {
        sources.check(compat, &check);
    }
}

/// The repro: `kb.h`, `kbtest.h`, `late.h` and `use.cpp`, with `kbtest`
/// standing for `kbtest.h`'s text.
fn repro(kbtest: &str, main: &str, check: impl Fn(&FrontEnd<'_, '_>) + Send + Sync) {
    unit(&[("kb.h", KB), ("kbtest.h", kbtest), ("late.h", LATE)], main, check);
}

fn file_named(fe: &FrontEnd<'_, '_>, loc: Loc) -> Option<String> {
    let (file, _) = fe.sm.offset_of(fe.sm.expansion_loc(loc))?;
    Path::new(fe.sm.file_name(file)).file_name().map(|f| f.to_string_lossy().into_owned())
}

fn file(fe: &FrontEnd<'_, '_>, name: &str) -> FileId {
    fe.sm
        .file_ids()
        .find(|&id| Path::new(fe.sm.file_name(id)).file_name().is_some_and(|f| f == name))
        .unwrap_or_else(|| panic!("missing file {name}"))
}

/// The location of `token` in the first `needle` of `text`, the text of
/// file `name`.
fn loc(fe: &FrontEnd<'_, '_>, name: &str, text: &str, needle: &str, token: &str) -> Loc {
    let offset = text.find(needle).unwrap() + needle.find(token).unwrap();
    fe.sm.loc(file(fe, name), u32::try_from(offset).unwrap())
}

/// The row of `role` whose expansion starts at `token` (see [`loc`]).
fn row(
    fe: &FrontEnd<'_, '_>,
    (name, text): (&str, &str),
    needle: &str,
    token: &str,
    role: RefRole,
) -> WrittenRefId {
    let want = fe.sm.offset_of(loc(fe, name, text, needle, token));
    fe.ast
        .written_refs
        .iter()
        .find(|(_, r)| r.role == role && fe.sm.offset_of(fe.sm.expansion_loc(r.range.lo)) == want)
        .map_or_else(
            || panic!("missing {role:?} row at {token} of {needle:?} in {name}"),
            |(id, _)| id,
        )
}

/// The written using-directives of file `name`, in declaration order.
fn directives(fe: &FrontEnd<'_, '_>, name: &str) -> Vec<DeclId> {
    fe.ast
        .decls
        .ids()
        .filter(|&d| {
            let node = fe.ast.decls.get(d);
            node.kind() == kiln_ast::decl::DeclKind::UsingDirective
                && !node.flags().contains(kiln_ast::decl::DeclFlags::IMPLICIT)
                && file_named(fe, node.loc()).as_deref() == Some(name)
        })
        .collect()
}

fn directive(fe: &FrontEnd<'_, '_>, name: &str) -> DeclId {
    let all = directives(fe, name);
    assert_eq!(all.len(), 1, "one directive in {name}");
    all[0]
}

fn sym(fe: &FrontEnd<'_, '_>, s: &str) -> Symbol {
    fe.ast.symbols().intern(s)
}

/// Moves the `legacy` opening of each of `files` whole.
fn segments(fe: &FrontEnd<'_, '_>, files: &[&str]) -> (Vec<DeclId>, Vec<OpeningWrapSegment>) {
    let openings: Vec<_> = files.iter().map(|f| opening(fe, f, "legacy")).collect();
    let segs = openings
        .iter()
        .map(|&opening| OpeningWrapSegment {
            opening,
            start: None,
            end: None,
            side: SplitSide::Moved,
        })
        .collect();
    (openings, segs)
}

/// The respelling of `directive` to `::acme` (or `written`).
fn to_acme(directive: DeclId, acme: &[Symbol]) -> SplitDirectiveRespelling<'_> {
    SplitDirectiveRespelling { directive, written: acme, rooted: true, target: acme }
}

/// The session moving `moved` with `respellings`.
fn respelled<'a, 'c>(
    fe: &'a FrontEnd<'a, 'c>,
    moved: &[&str],
    respellings: &[SplitDirectiveRespelling<'_>],
) -> Result<RequalSession<'a, 'c>, SplitSegmentRefusal> {
    let (openings, segs) = segments(fe, moved);
    RequalSession::with_respelled_split_segments(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        (&openings, &segs),
        sym(fe, "acme"),
        &[],
        respellings,
        &PlacementOptions::default(),
    )
}

/// The refusal of a respelled session, which must name `decl`.
fn refusal(
    result: Result<RequalSession<'_, '_>, SplitSegmentRefusal>,
    decl: DeclId,
) -> RequalReason {
    let Some(refusal) = result.err() else { panic!("the respelled session is accepted") };
    assert_eq!(refusal.decl, Some(decl), "{refusal:?}");
    refusal.reason
}

/// The `kiln_ast` split lookup of the same projection.
fn ast_lookup<'a, 'c>(
    fe: &'a FrontEnd<'a, 'c>,
    moved: &[&str],
    respellings: &[SplitDirectiveRespelling<'_>],
) -> Result<NamespaceLookupAt<'a, 'c>, NsViewError> {
    let (_, segs) = segments(fe, moved);
    let segs: Vec<_> = segs
        .iter()
        .map(|s| SplitSegment { opening: s.opening, start: s.start, end: s.end, side: s.side })
        .collect();
    NamespaceLookupAt::with_respelled_split_segments(
        fe.ast,
        fe.sm,
        None,
        &segs,
        sym(fe, "acme"),
        &[],
        respellings,
    )
}

/// `row` as written in `session`.
fn as_written(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
) -> Result<(), RequalReason> {
    respell_admissible(session, row, 0, NsRef::Real(fe.ast.tu), false).map(|_| ())
}

/// The rows of `use.cpp` the old leg relies on, by label.
fn use_rows(fe: &FrontEnd<'_, '_>, main: &str) -> Vec<(&'static str, WrittenRefId)> {
    let m = ("main.cpp", main);
    vec![
        ("f", row(fe, m, "f(APInt{1})", "f", RefRole::Expr)),
        ("APInt", row(fe, m, "f(APInt{1})", "APInt", RefRole::Type)),
        ("legacy::", row(fe, m, "legacy::stays", "legacy", RefRole::Nns)),
        ("stays", row(fe, m, "legacy::stays", "stays", RefRole::Expr)),
        ("directive", row(fe, m, "using namespace legacy;", "legacy", RefRole::UsingDirective)),
    ]
}

/// The certified rows of `kbtest.h` and its directive's own row.
fn kbtest_rows(fe: &FrontEnd<'_, '_>, kbtest: &str) -> (WrittenRefId, Vec<WrittenRefId>) {
    let k = ("kbtest.h", kbtest);
    (
        row(fe, k, "using namespace legacy;", "legacy", RefRole::UsingDirective),
        vec![
            row(fe, k, "f(APInt a)", "APInt", RefRole::Type),
            row(fe, k, "1ul == a", "==", RefRole::Operator),
        ],
    )
}

/// The headline. Before: every lookup that can reach `kbtest.h`'s directive
/// is unanswerable, so the old leg of `use.cpp` has no evidence. After the
/// respelling, `kbtest.h`'s directive nominates the moved `::acme` in the
/// projection, the old leg certifies in a segments session and in a pair
/// session, the directive is listed for respelling and its new text
/// certifies on its row.
#[test]
fn respelled_header_directive_proves_the_old_leg() {
    repro(KBTEST, USE, |fe| {
        let kbtest = directive(fe, "kbtest.h");
        let use_dir = directive(fe, "main.cpp");
        let acme = [sym(fe, "acme")];
        let resp = [to_acme(kbtest, &acme)];
        let rows = use_rows(fe, USE);
        let (kb_row, kb_rows) = kbtest_rows(fe, KBTEST);

        // Before (main 01963a4db).
        let plain = ast_lookup(fe, &["kb.h"], &[]).unwrap();
        assert_eq!(plain.split_directive_nominee(kbtest), Err(NsViewError::Unanswerable(kbtest)));
        assert_eq!(plain.split_directive_nominee(use_dir), Err(NsViewError::Unanswerable(kbtest)));
        let before = respelled(fe, &["kb.h"], &[]).unwrap();
        assert_eq!(before.respelled_directives(), []);
        for &(label, r) in &rows {
            assert_eq!(
                as_written(fe, &before, r),
                Err(RequalReason::NoEvidence),
                "before: {label}"
            );
        }

        // After.
        let lookup = ast_lookup(fe, &["kb.h"], &resp).unwrap();
        let moved = lookup.split_directive_nominee(kbtest).unwrap();
        assert!(matches!(moved, NsRef::New(_)), "{moved:?}");
        assert_eq!(lookup.split_directive_renamed(kbtest), Ok(Some(moved)));
        assert!(lookup.split_directive_respelled(kbtest));
        assert!(!lookup.split_directive_respelled(use_dir));
        let retained = lookup.split_directive_nominee(use_dir).unwrap();
        assert!(matches!(retained, NsRef::Real(_)), "{retained:?}");

        let after = respelled(fe, &["kb.h"], &resp).unwrap();
        let (openings, segs) = segments(fe, &["kb.h"]);
        let guard = [sym(fe, "acme")];
        let legacy = [sym(fe, "legacy")];
        let pair = SplitDirectivePair {
            retained_directive: use_dir,
            retained: &legacy,
            guard: Some(SplitGuardedImport {
                at: loc(fe, "main.cpp", USE, "int main", "int"),
                target: &guard,
                id: 1,
            }),
        };
        let paired = RequalSession::with_respelled_split_directive_pairs(
            fe.ast,
            fe.sm,
            fe.pp.record().unwrap(),
            (&openings, &segs),
            sym(fe, "acme"),
            &[],
            &[pair],
            &resp,
            &PlacementOptions::default(),
        )
        .unwrap();
        for (kind, session) in [("segments", &after), ("pair", &paired)] {
            assert_eq!(session.respelled_directives(), [kb_row], "{kind}");
            for &(label, r) in &rows {
                assert_eq!(as_written(fe, session, r), Ok(()), "{kind}: {label}");
            }
            for &r in &kb_rows {
                assert_eq!(as_written(fe, session, r), Ok(()), "{kind}: {r:?}");
            }
            // The old text no longer nominates the moved part; the new one
            // certifies on the directive's row.
            assert_eq!(
                as_written(fe, session, kb_row),
                Err(RequalReason::QualifierUnstable),
                "{kind}"
            );
            assert_eq!(projected_respell_target(session, kb_row, 1), Ok(moved), "{kind}");
            assert_eq!(
                respell_admissible_written(session, kb_row, 1, moved, &acme, true),
                Ok(()),
                "{kind}"
            );
        }
        // The pair independence proof does not cover client respellings.
        assert_eq!(
            paired.split_directive_pair_independence(&[], &[]),
            kiln_driver::SplitOpeningIndependence::Unknown
        );
    });
}

/// The edited repro: `kb.h`'s opening renamed, `kbtest.h` retargeted and
/// `use.cpp` written as a pair. `headers` is where the edited headers live.
fn edited_main(headers: &str) -> String {
    format!(
        "#include \"{headers}/kbtest.h\"\n#include \"{headers}/late.h\"\nusing namespace ::legacy;\nnamespace acme {{}} using namespace ::acme;\nint main() {{ return f(APInt{{1}}) && legacy::stays() == 2 ? 0 : 1; }}\n"
    )
}

/// clang 19 and 22 accept the original and the edited text with the same
/// result, and reject the edit that keeps `kbtest.h`'s old spelling.
#[test]
fn clang_accepts_the_original_and_the_respelled_text() {
    let sources = Sources::new("", "");
    let dir = &sources.0;
    let edited = dir.join("edited");
    let stale = dir.join("stale");
    for d in [&edited, &stale] {
        std::fs::create_dir_all(d).unwrap();
        std::fs::write(d.join("kb.h"), KB.replace("namespace legacy", "namespace acme")).unwrap();
        std::fs::write(d.join("late.h"), LATE).unwrap();
    }
    for (name, text) in [("kb.h", KB), ("kbtest.h", KBTEST), ("late.h", LATE)] {
        std::fs::write(dir.join(name), text).unwrap();
    }
    std::fs::write(
        edited.join("kbtest.h"),
        KBTEST.replace("using namespace legacy;", "using namespace ::acme;"),
    )
    .unwrap();
    std::fs::write(stale.join("kbtest.h"), KBTEST).unwrap();
    for compat in ["19", "22"] {
        clang(&sources, compat, USE, None);
        clang(&sources, compat, &edited_main("edited"), None);
        clang(&sources, compat, &edited_main("stale"), Some("unknown type name 'APInt'"));
    }
}

/// A target path that names no namespace at the directive, or a written
/// path that finds another part than the target, is refused, naming the
/// directive. The retained part of `legacy` is first opened after
/// `kbtest.h` (in `late.h`), so `::legacy` names nothing at its directive
/// either; `use.cpp`'s directive, after `late.h`, can be respelled to it.
#[test]
fn wrong_target_path_is_refused() {
    repro(KBTEST, USE, |fe| {
        let kbtest = directive(fe, "kbtest.h");
        let use_dir = directive(fe, "main.cpp");
        let acme = [sym(fe, "acme")];
        let nope = [sym(fe, "nope")];
        let legacy = [sym(fe, "legacy")];
        let cases = [
            ("no such namespace", &nope[..], &nope[..]),
            ("written finds no retained part yet", &legacy[..], &acme[..]),
            ("written finds nothing", &nope[..], &acme[..]),
            ("no retained part yet", &legacy[..], &legacy[..]),
        ];
        for (label, written, target) in cases {
            let resp =
                [SplitDirectiveRespelling { directive: kbtest, written, rooted: true, target }];
            let wrong = R(C::WrongTarget(kbtest));
            assert_eq!(refusal(respelled(fe, &["kb.h"], &resp), kbtest), wrong, "{label}");
            assert_eq!(
                ast_lookup(fe, &["kb.h"], &resp).err(),
                Some(NsViewError::InvalidDirectiveRespelling(C::WrongTarget(kbtest))),
                "{label}"
            );
        }
        // After `late.h`: the retained part is a valid target, the moved
        // part is not found by `legacy`.
        let mut resp = [
            to_acme(kbtest, &acme),
            SplitDirectiveRespelling {
                directive: use_dir,
                written: &legacy,
                rooted: true,
                target: &acme,
            },
        ];
        assert_eq!(refusal(respelled(fe, &["kb.h"], &resp), use_dir), R(C::WrongTarget(use_dir)));
        resp[1].target = &legacy;
        let session = respelled(fe, &["kb.h"], &resp).unwrap();
        assert_eq!(session.respelled_directives().len(), 2);
        let stays = row(fe, ("main.cpp", USE), "legacy::stays", "stays", RefRole::Expr);
        assert_eq!(as_written(fe, &session, stays), Ok(()));
    });
}

#[allow(non_snake_case)]
fn R(conflict: SplitDirectiveRespellingConflict) -> RequalReason {
    RequalReason::DirectiveRespelling(conflict)
}

/// An unrooted `acme` at the directive finds the enclosing namespace's own
/// `acme`, not the moved `::acme`: refused. In an unnamed namespace the
/// two are also ambiguous from the enclosing scope; in a named one only the
/// directive's own scope sees the shadowing namespace.
#[test]
fn respelling_shadowed_at_the_directive_is_refused() {
    for kbtest in [
        "#include \"kb.h\"\nnamespace { namespace acme {} using namespace legacy; constexpr bool f(APInt a) { return 1ul == a; } }\n",
        "#include \"kb.h\"\nnamespace wrap { namespace acme {} using namespace legacy; constexpr bool f(APInt a) { return 1ul == a; } }\nusing wrap::f;\n",
    ] {
        repro(kbtest, USE, |fe| {
            let d = directive(fe, "kbtest.h");
            let acme = [sym(fe, "acme")];
            let resp = [SplitDirectiveRespelling {
                directive: d,
                written: &acme,
                rooted: false,
                target: &acme,
            }];
            assert_eq!(
                refusal(respelled(fe, &["kb.h"], &resp), d),
                R(C::WrongTarget(d)),
                "{kbtest}"
            );
            // Rooted, it finds the moved namespace.
            assert!(respelled(fe, &["kb.h"], &[to_acme(d, &acme)]).is_ok(), "{kbtest}");
        });
    }
}

/// `kbtest.h` names the stayer `stays` (from an earlier retained header)
/// through the directive. After the respelling the directive no longer
/// reaches it: the row loses its answer instead of passing.
#[test]
fn stayer_through_the_respelled_directive_loses_its_answer() {
    let kbtest = "#include \"kb.h\"\n#include \"early.h\"\nnamespace { using namespace legacy; constexpr bool f(APInt a) { return 1ul == a && stays() == 2; } }\n";
    let early = "namespace legacy { constexpr int stays() { return 2; } }\n";
    let main = "#include \"kbtest.h\"\nint main() { return f(APInt{1}) ? 0 : 1; }\n";
    unit(&[("kb.h", KB), ("kbtest.h", kbtest), ("early.h", early)], main, |fe| {
        let d = directive(fe, "kbtest.h");
        let acme = [sym(fe, "acme")];
        let session = respelled(fe, &["kb.h"], &[to_acme(d, &acme)]).unwrap();
        let k = ("kbtest.h", kbtest);
        let stays = row(fe, k, "stays()", "stays", RefRole::Expr);
        let apint = row(fe, k, "f(APInt a)", "APInt", RefRole::Type);
        assert_eq!(as_written(fe, &session, apint), Ok(()));
        assert_eq!(as_written(fe, &session, stays), Err(RequalReason::QualifierUnstable));
        // The kiln_ast lookup of `stays` at the call: unanswerable before,
        // nothing found through the respelled nomination after.
        let at = loc(fe, "kbtest.h", kbtest, "stays()", "stays");
        let enclosing = fe.ast.written_refs.get(stays).enclosing.unwrap();
        let name = kiln_ast::names::DeclName::ident(sym(fe, "stays"));
        let kind = kiln_ast::lookup::LookupKind::All;
        let found = |resp: &[SplitDirectiveRespelling<'_>]| {
            let lookup = ast_lookup(fe, &["kb.h"], resp).unwrap();
            lookup.lookup(at, enclosing, &[], false, name, kind).unwrap().unwrap().found
        };
        assert!(matches!(found(&[]), kiln_ast::lookup::NsLookupResult::Found(_)));
        assert_eq!(found(&[to_acme(d, &acme)]), kiln_ast::lookup::NsLookupResult::NotFound);
    });
}

/// An overload set split across the sides: `g(int)` moves, `g(long)` stays.
/// Through the respelled directive only the moved overload is found. A call
/// that selected the moved overload keeps its meaning (a subset of the
/// candidates that keeps the selected one, as for any unqualified call); a
/// call that selected the stayer, and a use of the whole set, lose their
/// answer.
#[test]
fn split_overload_set_through_the_respelled_directive_is_refused() {
    let kb = "namespace legacy { constexpr int g(int) { return 1; } }\n";
    let early = "namespace legacy { constexpr int g(long) { return 2; } }\n";
    let kbtest = "#include \"kb.h\"\n#include \"early.h\"\nnamespace { using namespace legacy; constexpr int f() { return g(1) + g(1L); } constexpr int (*p)(int) = g; }\n";
    let main = "#include \"kbtest.h\"\nint main() { return f() == 3 && p(0) == 1 ? 0 : 1; }\n";
    unit(&[("kb.h", kb), ("kbtest.h", kbtest), ("early.h", early)], main, |fe| {
        let d = directive(fe, "kbtest.h");
        let acme = [sym(fe, "acme")];
        let session = respelled(fe, &["kb.h"], &[to_acme(d, &acme)]).unwrap();
        let k = ("kbtest.h", kbtest);
        let moved = row(fe, k, "g(1)", "g", RefRole::Expr);
        let stayer = row(fe, k, "g(1L)", "g", RefRole::Expr);
        let whole = row(fe, k, "= g;", "g", RefRole::Expr);
        assert_eq!(as_written(fe, &session, moved), Ok(()));
        assert_eq!(as_written(fe, &session, stayer), Err(RequalReason::QualifierUnstable));
        assert_eq!(as_written(fe, &session, whole), Err(RequalReason::QualifierUnstable));
    });
}

/// The moved `::acme` is first opened after the directive: the respelled
/// nomination is resolved at the directive, where nothing is named `acme`.
#[test]
fn target_declared_after_the_directive_is_refused() {
    let early = "namespace legacy { constexpr int stays() { return 2; } }\n";
    let kbtest = "#include \"early.h\"\nnamespace { using namespace legacy; }\n";
    let main = "#include \"kbtest.h\"\n#include \"kb.h\"\nint main() { return APInt{1} == APInt{1} ? 1 : stays() - 2; }\n";
    let kb = "namespace legacy { struct APInt { int v; constexpr bool operator==(const APInt&) const = default; }; }\n";
    unit(&[("kb.h", kb), ("kbtest.h", kbtest), ("early.h", early)], main, |fe| {
        let d = directive(fe, "kbtest.h");
        let acme = [sym(fe, "acme")];
        assert_eq!(
            refusal(respelled(fe, &["kb.h"], &[to_acme(d, &acme)]), d),
            R(C::WrongTarget(d))
        );
    });
}

/// Position stays exact: `tag` before the respelled directive finds the
/// global `tag`; through the moved `::acme` it would be ambiguous with
/// `acme::tag` had the nomination applied before the directive. After the
/// directive `APInt` is found through it.
#[test]
fn lookup_before_the_directive_keeps_its_answer() {
    let kb = "namespace legacy { struct APInt { int v; }; constexpr int tag = 1; }\n";
    let main = "#include \"kb.h\"\n#include \"late.h\"\nconstexpr int tag = 0;\nconstexpr int early() { return tag; }\nusing namespace legacy;\nint main() { return early() + APInt{1}.v - 1; }\n";
    unit(&[("kb.h", kb), ("late.h", LATE)], main, |fe| {
        let d = directive(fe, "main.cpp");
        let acme = [sym(fe, "acme")];
        let m = ("main.cpp", main);
        let tag = row(fe, m, "return tag", "tag", RefRole::Expr);
        let apint = row(fe, m, "APInt{1}", "APInt", RefRole::Type);
        let session = respelled(fe, &["kb.h"], &[to_acme(d, &acme)]).unwrap();
        assert_eq!(as_written(fe, &session, tag), Ok(()));
        assert_eq!(as_written(fe, &session, apint), Ok(()));
        // Today the text nominates the retained part, and `APInt` is lost.
        let today = respelled(fe, &["kb.h"], &[]).unwrap();
        assert_eq!(as_written(fe, &today, tag), Ok(()));
        assert_eq!(as_written(fe, &today, apint), Err(RequalReason::QualifierUnstable));
    });
}

/// A directive written by a macro, wholly or in its nominated name, keeps
/// today's text reading: a respelling of it is refused.
#[test]
fn macro_written_directive_is_refused() {
    for kbtest in [
        "#include \"kb.h\"\n#define USE_LEGACY using namespace legacy;\nnamespace { USE_LEGACY constexpr bool f(APInt a) { return 1ul == a; } }\n",
        "#include \"kb.h\"\n#define NS legacy\nnamespace { using namespace NS; constexpr bool f(APInt a) { return 1ul == a; } }\n",
    ] {
        repro(kbtest, USE, |fe| {
            let d = directive(fe, "kbtest.h");
            let acme = [sym(fe, "acme")];
            assert_eq!(
                refusal(respelled(fe, &["kb.h"], &[to_acme(d, &acme)]), d),
                R(C::MacroWritten(d)),
                "{kbtest}"
            );
        });
    }
}

/// Listing a directive twice is refused, even with the same respelling.
#[test]
fn respelling_twice_is_refused() {
    repro(KBTEST, USE, |fe| {
        let d = directive(fe, "kbtest.h");
        let acme = [sym(fe, "acme")];
        let resp = [to_acme(d, &acme), to_acme(d, &acme)];
        assert_eq!(refusal(respelled(fe, &["kb.h"], &resp), d), R(C::DuplicateDirective(d)));
    });
}

/// A directive the split already reads by an inferred respelling (WP-5136:
/// its nominee moves whole) has that contract; a client respelling of it is
/// refused. So is a respelling of a pair's retained directive.
#[test]
fn respelling_a_renamed_or_paired_directive_is_refused() {
    let kb = "namespace legacy { namespace inner { constexpr int k() { return 0; } } }\n";
    let main = "#include \"kb.h\"\n#include \"late.h\"\nusing namespace legacy::inner;\nint main() { return k() + legacy::stays() - 2; }\n";
    unit(&[("kb.h", kb), ("late.h", LATE)], main, |fe| {
        let d = directive(fe, "main.cpp");
        let path = [sym(fe, "acme"), sym(fe, "inner")];
        let inferred = respelled(fe, &["kb.h"], &[]).unwrap();
        assert_eq!(inferred.respelled_directives().len(), 1);
        let resp = [SplitDirectiveRespelling {
            directive: d,
            written: &path,
            rooted: true,
            target: &path,
        }];
        assert_eq!(refusal(respelled(fe, &["kb.h"], &resp), d), R(C::InferredRespelling(d)));
    });
    repro(KBTEST, USE, |fe| {
        let kbtest = directive(fe, "kbtest.h");
        let use_dir = directive(fe, "main.cpp");
        let acme = [sym(fe, "acme")];
        let legacy = [sym(fe, "legacy")];
        let (openings, segs) = segments(fe, &["kb.h"]);
        let pair =
            SplitDirectivePair { retained_directive: use_dir, retained: &legacy, guard: None };
        let result = RequalSession::with_respelled_split_directive_pairs(
            fe.ast,
            fe.sm,
            fe.pp.record().unwrap(),
            (&openings, &segs),
            sym(fe, "acme"),
            &[],
            &[pair],
            &[to_acme(kbtest, &acme), to_acme(use_dir, &acme)],
            &PlacementOptions::default(),
        );
        assert_eq!(refusal(result, use_dir), R(C::PairDirective(use_dir)));
    });
}

/// A namespace alias is not a directive and cannot be respelled; a target
/// spelled through an alias is not the target's path and is refused. The
/// alias may be written in the respelled nomination.
#[test]
fn alias_respelling_or_alias_target_is_refused() {
    let main =
        USE.replace("using namespace legacy;", "namespace L = legacy;\nusing namespace legacy;");
    repro(KBTEST, &main, |fe| {
        let kbtest = directive(fe, "kbtest.h");
        let d = directive(fe, "main.cpp");
        let alias = fe
            .ast
            .decls
            .ids()
            .find(|&a| {
                fe.ast.decls.get(a).kind() == kiln_ast::decl::DeclKind::NamespaceAlias
                    && file_named(fe, fe.ast.decls.get(a).loc()).as_deref() == Some("main.cpp")
            })
            .unwrap();
        let acme = [sym(fe, "acme")];
        let l = [sym(fe, "L")];
        let legacy = [sym(fe, "legacy")];
        let k = to_acme(kbtest, &acme);
        assert_eq!(
            refusal(respelled(fe, &["kb.h"], &[k, to_acme(alias, &acme)]), alias),
            R(C::NotADirective(alias))
        );
        let resp =
            [k, SplitDirectiveRespelling { directive: d, written: &l, rooted: true, target: &l }];
        assert_eq!(refusal(respelled(fe, &["kb.h"], &resp), d), R(C::WrongTarget(d)));
        let resp = [
            k,
            SplitDirectiveRespelling { directive: d, written: &l, rooted: true, target: &legacy },
        ];
        let session = respelled(fe, &["kb.h"], &resp).unwrap();
        let stays = row(fe, ("main.cpp", &main), "legacy::stays", "stays", RefRole::Expr);
        assert_eq!(as_written(fe, &session, stays), Ok(()));
    });
}

/// With another directive respelled, the unlisted `kbtest.h` directive keeps
/// today's reading: the old leg still has no evidence.
#[test]
fn unlisted_directive_keeps_todays_answer() {
    let late = "namespace legacy { constexpr int stays() { return 2; } }\nnamespace other { constexpr int o = 0; }\nusing namespace other;\n";
    unit(&[("kb.h", KB), ("kbtest.h", KBTEST), ("late.h", late)], USE, |fe| {
        let kbtest = directive(fe, "kbtest.h");
        let other_dir = directive(fe, "late.h");
        let other = [sym(fe, "other")];
        let resp = [SplitDirectiveRespelling {
            directive: other_dir,
            written: &other,
            rooted: true,
            target: &other,
        }];
        let session = respelled(fe, &["kb.h"], &resp).unwrap();
        for (label, r) in use_rows(fe, USE) {
            assert_eq!(as_written(fe, &session, r), Err(RequalReason::NoEvidence), "{label}");
        }
        let lookup = ast_lookup(fe, &["kb.h"], &resp).unwrap();
        assert_eq!(lookup.split_directive_nominee(kbtest), Err(NsViewError::Unanswerable(kbtest)));
        assert!(lookup.split_directive_respelled(other_dir));
    });
}

/// `1ul == a`: the operator is found by ordinary lookup through the
/// directive and by argument-dependent lookup in `APInt`'s namespace, both
/// the moved `acme` after the respelling. A retained operator that only the
/// directive reached (the operand's class is global) loses its answer.
#[test]
fn adl_through_the_respelled_nomination() {
    repro(KBTEST, USE, |fe| {
        let d = directive(fe, "kbtest.h");
        let acme = [sym(fe, "acme")];
        let session = respelled(fe, &["kb.h"], &[to_acme(d, &acme)]).unwrap();
        let op = row(fe, ("kbtest.h", KBTEST), "1ul == a", "==", RefRole::Operator);
        assert_eq!(as_written(fe, &session, op), Ok(()));
    });
    let early = "struct G { int v; };\nnamespace legacy { constexpr bool operator==(unsigned long, const G& g) { return g.v == 1; } }\n";
    let kbtest = "#include \"kb.h\"\n#include \"early.h\"\nnamespace { using namespace legacy; constexpr bool f(APInt a) { return a.v == 1 && 1ul == G{1}; } }\n";
    let main = "#include \"kbtest.h\"\nint main() { return f(APInt{1}) ? 0 : 1; }\n";
    unit(&[("kb.h", KB), ("kbtest.h", kbtest), ("early.h", early)], main, |fe| {
        let d = directive(fe, "kbtest.h");
        let acme = [sym(fe, "acme")];
        let session = respelled(fe, &["kb.h"], &[to_acme(d, &acme)]).unwrap();
        let op = row(fe, ("kbtest.h", kbtest), "1ul == G{1}", "==", RefRole::Operator);
        assert_eq!(as_written(fe, &session, op), Err(RequalReason::QualifierUnstable));
    });
}

/// A header directive is seen by every includer: each unit respells it
/// and certifies. A header without a guard, included twice, declares the
/// directive twice: both copies must be respelled alike.
#[test]
fn header_directive_seen_by_two_includers() {
    let other = "#include \"kbtest.h\"\nint g() { return f(APInt{1}) ? 0 : 1; }\n#include \"late.h\"\nint main() { return g() + legacy::stays() - 2; }\n";
    for main in [USE, other] {
        repro(KBTEST, main, |fe| {
            let d = directive(fe, "kbtest.h");
            let acme = [sym(fe, "acme")];
            let session = respelled(fe, &["kb.h"], &[to_acme(d, &acme)]).unwrap();
            let apint = row(fe, ("main.cpp", main), "f(APInt{1})", "APInt", RefRole::Type);
            assert_eq!(as_written(fe, &session, apint), Ok(()));
        });
    }
    // Where nothing of `legacy` stays, the split reads the directive by
    // the inferred respelling (WP-5136) and a client one is refused.
    let whole = "#include \"kbtest.h\"\nint main() { return f(APInt{1}) ? 0 : 1; }\n";
    repro(KBTEST, whole, |fe| {
        let d = directive(fe, "kbtest.h");
        let acme = [sym(fe, "acme")];
        assert_eq!(
            refusal(respelled(fe, &["kb.h"], &[to_acme(d, &acme)]), d),
            R(C::InferredRespelling(d))
        );
    });
    let twice = "using namespace legacy;\n";
    let main = "#include \"kb.h\"\n#include \"late.h\"\n#include \"twice.h\"\n#include \"twice.h\"\nint main() { return APInt{1}.v - 1; }\n";
    unit(&[("kb.h", KB), ("late.h", LATE), ("twice.h", twice)], main, |fe| {
        let copies = directives(fe, "twice.h");
        assert_eq!(copies.len(), 2);
        let acme = [sym(fe, "acme")];
        assert_eq!(
            refusal(respelled(fe, &["kb.h"], &[to_acme(copies[0], &acme)]), copies[1]),
            R(C::UnrespelledCopy(copies[1]))
        );
        let both = [to_acme(copies[0], &acme), to_acme(copies[1], &acme)];
        // Both copies resolve, but text delivered twice has no single
        // meaning to certify a spelling on (as for any row in it).
        let lookup = ast_lookup(fe, &["kb.h"], &both).unwrap();
        for &copy in &copies {
            assert!(matches!(lookup.split_directive_nominee(copy), Ok(NsRef::New(_))));
        }
        assert_eq!(refusal(respelled(fe, &["kb.h"], &both), copies[0]), RequalReason::NoEvidence);
    });
}
