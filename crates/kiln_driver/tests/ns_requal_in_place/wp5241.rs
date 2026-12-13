//! Standalone tag forward redeclarations and unqualified friend tags in
//! projected namespace openings (`[dcl.type.elab]/1`, `[class.name]`,
//! `[dcl.enum]`, `[class.friend]`, `[basic.scope.pdecl]`).

use kiln_ast::decl::DeclKind;
use kiln_ast::ns_lookup::{NsCounterfactual, NsRef, SplitSide};
use kiln_ast::written_refs::{RefRole, WrittenRefId};
use kiln_driver::{
    AddedUsingDirective, BoundarySide, OpeningWrapSegment, RequalReason, RequalSession,
    requal_admissible, respell_admissible, respell_admissible_projected,
};
use kiln_source::Loc;

use RequalReason as R;

use super::member::clang;
use super::*;

fn loc_in(fe: &FrontEnd<'_, '_>, source: &str, needle: &str, prefix: &str) -> Loc {
    let offset = u32::try_from(
        source.find(needle).unwrap_or_else(|| panic!("missing {needle:?}")) + prefix.len(),
    )
    .unwrap();
    fe.sm.loc(fe.main_file.unwrap(), offset)
}

fn loc_nth(fe: &FrontEnd<'_, '_>, source: &str, needle: &str, nth: usize, prefix: &str) -> Loc {
    let mut start = 0;
    for i in 0..=nth {
        let rel = source[start..]
            .find(needle)
            .unwrap_or_else(|| panic!("missing occurrence #{i} of {needle:?}"));
        let pos = start + rel;
        if i == nth {
            let offset = u32::try_from(pos + prefix.len()).unwrap();
            return fe.sm.loc(fe.main_file.unwrap(), offset);
        }
        start = pos + needle.len();
    }
    unreachable!()
}

fn ref_at(fe: &FrontEnd<'_, '_>, target: Loc, role: RefRole, label: &str) -> WrittenRefId {
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| {
            let lo = fe.sm.expansion_loc(r.range.lo);
            (r.role == role && fe.sm.offset_of(lo) == fe.sm.offset_of(target)).then_some(id)
        })
        .unwrap_or_else(|| panic!("missing {role:?} row for {label}"))
}

fn has_ref_at(fe: &FrontEnd<'_, '_>, target: Loc) -> bool {
    fe.ast.written_refs.iter().any(|(_, r)| {
        let lo = fe.sm.expansion_loc(r.range.lo);
        fe.sm.offset_of(lo) == fe.sm.offset_of(target)
    })
}

fn cut_two_segments<'a>(
    fe: &'a FrontEnd<'a, '_>,
    src: &str,
    cut_needle: &str,
    first_side: SplitSide,
    second_side: SplitSide,
    added: &[AddedUsingDirective<'_>],
) -> RequalSession<'a, 'static> {
    let op = opening(fe, "main.cpp", "legacy");
    let cut = loc_in(fe, src, cut_needle, "");
    let segments = [
        OpeningWrapSegment { opening: op, start: None, end: Some(cut), side: first_side },
        OpeningWrapSegment { opening: op, start: Some(cut), end: None, side: second_side },
    ];
    let acme = fe.ast.symbols().intern("acme");
    RequalSession::with_split_segments(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[op],
        &segments,
        acme,
        added,
    )
    .unwrap()
}

/// Whole-opening moves (`with_retained_openings`) certify keeping unqualified
/// standalone tag forward redeclarations (`struct`, `class`, `union`, class
/// template, unscoped/scoped opaque `enum`, redeclaration after definition,
/// and tag hidden behind an ordinary variable) in place while refusing every
/// attempt to attach a qualifier (`[dcl.type.elab]/1`, `[class.name]`,
/// `[dcl.enum]`).
#[test]
fn standalone_tag_forward_redecls_certify_unqualified_in_whole_opening_move() {
    const SRC: &str = "\
namespace legacy {
  struct P;
  struct P;
  struct P { int x; };

  struct After { int a; };
  struct After;

  struct Shadowed;
  int Shadowed;
  struct Shadowed;
  struct Shadowed { int v; };

  class C;
  class C;
  class C { public: int y; };

  union U;
  union U;
  union U { int i; long l; };

  template<class T> struct TT;
  template<class T> struct TT;
  template<class T> struct TT { T v; };

  enum Mode : int;
  enum Mode : int;
  enum Mode : int { A = 1, B = 2 };

  enum class Scoped : int;
  enum class Scoped : int;
  enum class Scoped : int { K = 3 };
}
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let op = opening(fe, "main.cpp", "legacy");
            let acme = ast.symbols().intern("acme");
            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[op],
                acme,
                &[],
            )
            .unwrap();
            let tu = NsRef::Real(ast.tu);
            let acme_ns = NsRef::New(0);

            let cases = [
                ("struct P;", 1, "struct ", "struct P"),
                ("struct After;", 0, "struct ", "struct After"),
                ("struct Shadowed;", 1, "struct ", "struct Shadowed"),
                ("class C;", 1, "class ", "class C"),
                ("union U;", 1, "union ", "union U"),
                ("template<class T> struct TT;", 1, "template<class T> struct ", "template TT"),
                ("enum Mode : int;", 1, "enum ", "enum Mode"),
                ("enum class Scoped : int;", 1, "enum class ", "enum class Scoped"),
            ];
            for (needle, nth, prefix, label) in cases {
                let loc = loc_nth(fe, SRC, needle, nth, prefix);
                let id = ref_at(fe, loc, RefRole::Elaborated, label);

                assert_eq!(
                    session.projected_ref_owner(id),
                    Ok(acme_ns),
                    "c{compat} {label}: projected owner must be moved namespace"
                );
                assert_eq!(
                    respell_admissible(&session, id, 0, tu, false),
                    Ok(vec![]),
                    "c{compat} {label}: keeping unqualified in whole-opening move must certify"
                );
                for (target, rooted, desc) in [
                    (acme_ns, false, "relative qualifier"),
                    (acme_ns, true, "rooted qualifier"),
                    (tu, true, "global root"),
                ] {
                    assert_eq!(
                        respell_admissible(&session, id, 0, target, rooted),
                        Err(R::DeclaratorId),
                        "c{compat} {label}: adding {desc} must refuse with DeclaratorId"
                    );
                    assert_eq!(
                        requal_admissible(&session, id, target, rooted),
                        Err(R::DeclaratorId),
                        "c{compat} {label}: requal adding {desc} must refuse with DeclaratorId"
                    );
                }
                assert_eq!(
                    respell_admissible_projected(&session, id, 0, false),
                    Err(R::DeclaratorId),
                    "c{compat} {label}: projected qualification must refuse with DeclaratorId"
                );
                assert_eq!(
                    respell_admissible(&session, id, 1, tu, false),
                    Err(R::UnsupportedForm),
                    "c{compat} {label}: non-zero replaced on unqualified tag must refuse"
                );
            }
        });

        let moved_program = "\
namespace acme {
  struct P;
  struct P;
  struct P { int x; };

  struct After { int a; };
  struct After;

  struct Shadowed;
  int Shadowed;
  struct Shadowed;
  struct Shadowed { int v; };

  class C;
  class C;
  class C { public: int y; };

  union U;
  union U;
  union U { int i; long l; };

  template<class T> struct TT;
  template<class T> struct TT;
  template<class T> struct TT { T v; };

  enum Mode : int;
  enum Mode : int;
  enum Mode : int { A = 1, B = 2 };

  enum class Scoped : int;
  enum class Scoped : int;
  enum class Scoped : int { K = 3 };
}
int main() {
  acme::P p{10};
  acme::After a{1};
  struct acme::Shadowed sh{2};
  acme::C c{20};
  acme::U u{30};
  acme::TT<int> t{40};
  acme::Mode m = acme::B;
  acme::Scoped s = acme::Scoped::K;
  return (p.x + a.a + sh.v + c.y + u.i + t.v + int(m) + int(s)) == 108 ? 0 : 1;
}
";
        clang(&sources, compat, moved_program, None);

        let bad_qualified = "\
namespace acme {
  struct P;
  struct acme::P;
  struct P { int x; };
}
int main() { return 0; }
";
        clang(&sources, compat, bad_qualified, Some("forward declaration of struct cannot have"));
    }
}

/// Splitting a tag's forward redeclarations or definition across retained and
/// moved sides would declare a distinct tag on each side (`[dcl.type.elab]/1`,
/// `[class.name]`). Every split direction — including with an inserted
/// `using namespace` directive — must refuse keeping the forward redeclaration
/// unqualified.
#[test]
fn standalone_tag_forward_redecls_refuse_across_split_segments() {
    let cases = [
        (
            "struct P",
            "\
namespace legacy {
  struct P;
  // cut1
  struct P;
  // cut2
  struct P { int x; };
}
",
            "struct P;",
            1,
            "struct ",
        ),
        (
            "class C",
            "\
namespace legacy {
  class C;
  // cut1
  class C;
  // cut2
  class C { int x; };
}
",
            "class C;",
            1,
            "class ",
        ),
        (
            "union U",
            "\
namespace legacy {
  union U;
  // cut1
  union U;
  // cut2
  union U { int i; long l; };
}
",
            "union U;",
            1,
            "union ",
        ),
        (
            "template TT",
            "\
namespace legacy {
  template<class T> struct TT;
  // cut1
  template<class T> struct TT;
  // cut2
  template<class T> struct TT { T v; };
}
",
            "template<class T> struct TT;",
            1,
            "template<class T> struct ",
        ),
        (
            "enum Mode",
            "\
namespace legacy {
  enum Mode : int;
  // cut1
  enum Mode : int;
  // cut2
  enum Mode : int { A = 1 };
}
",
            "enum Mode : int;",
            1,
            "enum ",
        ),
    ];

    for (label, src, needle, nth, prefix) in cases {
        let sources = Sources::new("", src);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let tu = NsRef::Real(ast.tu);
                let acme = ast.symbols().intern("acme");
                let loc = loc_nth(fe, src, needle, nth, prefix);
                let id = ref_at(fe, loc, RefRole::Elaborated, label);

                // (1) First decl retained in legacy, second decl + definition moved to acme.
                let s1 = cut_two_segments(
                    fe,
                    src,
                    "  // cut1",
                    SplitSide::Retained,
                    SplitSide::Moved,
                    &[],
                );
                assert_eq!(
                    respell_admissible(&s1, id, 0, tu, false),
                    Err(R::QualifierUnstable),
                    "c{compat} {label}: retained 1st + moved 2nd must refuse"
                );

                // (2) First decl moved to acme, second decl + definition retained in legacy,
                // both without and with an added `using namespace ::acme;` at the cut.
                let s2 = cut_two_segments(
                    fe,
                    src,
                    "  // cut1",
                    SplitSide::Moved,
                    SplitSide::Retained,
                    &[],
                );
                assert_eq!(
                    respell_admissible(&s2, id, 0, tu, false),
                    Err(R::QualifierUnstable),
                    "c{compat} {label}: moved 1st + retained 2nd must refuse"
                );

                let cut1 = loc_in(fe, src, "  // cut1", "");
                let acme_path = [acme];
                let added = [AddedUsingDirective {
                    at: cut1,
                    written: &acme_path,
                    rooted: true,
                    target: &acme_path,
                    at_boundary: Some(BoundarySide::StartsSegment),
                }];
                let s2_udir = cut_two_segments(
                    fe,
                    src,
                    "  // cut1",
                    SplitSide::Moved,
                    SplitSide::Retained,
                    &added,
                );
                assert_eq!(
                    respell_admissible(&s2_udir, id, 0, tu, false),
                    Err(R::QualifierUnstable),
                    "c{compat} {label}: moved 1st + retained 2nd with using-directive must refuse"
                );

                // (3) Both forward decls retained in legacy, later definition moved to acme.
                let s3 = cut_two_segments(
                    fe,
                    src,
                    "  // cut2",
                    SplitSide::Retained,
                    SplitSide::Moved,
                    &[],
                );
                assert_eq!(
                    respell_admissible(&s3, id, 0, tu, false),
                    Err(R::QualifierUnstable),
                    "c{compat} {label}: retained forward decls + moved definition must refuse"
                );
            });
        }
    }

    // Non-split counterfactual: moving the first `struct P;` to `acme` while
    // `using namespace acme;` is in `legacy` makes unqualified lookup find
    // `acme::P`, yet keeping the second `struct P;` in `legacy` still declares
    // a distinct `legacy::P` and must refuse via direct ownership.
    const CF_SRC: &str = "\
namespace acme {}
namespace legacy {
  using namespace acme;
  struct P;
  struct P;
}
";
    let cf_sources = Sources::new("", CF_SRC);
    for compat in ["19", "22"] {
        cf_sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy_ns = ast.primary_context(opening(fe, "main.cpp", "legacy"));
            let acme_ns = ast.primary_context(opening(fe, "main.cpp", "acme"));
            let first_loc = loc_nth(fe, CF_SRC, "struct P;", 0, "struct ");
            let first_p = ast
                .decls
                .ids()
                .find(|&d| {
                    let n = ast.decls.get(d);
                    n.kind() == DeclKind::CXXRecord
                        && fe.sm.offset_of(n.loc()) == fe.sm.offset_of(first_loc)
                })
                .unwrap();
            let second_id = ref_at(
                fe,
                loc_nth(fe, CF_SRC, "struct P;", 1, "struct "),
                RefRole::Elaborated,
                "P",
            );
            let cf = NsCounterfactual {
                add: &[(NsRef::Real(acme_ns), first_p)],
                remove: &[(NsRef::Real(legacy_ns), first_p)],
                ..NsCounterfactual::NONE
            };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            assert_eq!(
                respell_admissible(&session, second_id, 0, NsRef::Real(ast.tu), false),
                Err(R::QualifierUnstable),
                "c{compat}: counterfactual move with using-directive must refuse"
            );
        });

        let split_bad = "\
namespace legacy {
  struct P;
}
namespace acme {
  struct P;
  struct P { int x; };
}
int use(legacy::P *p) { return p->x; }
int main() { return 0; }
";
        clang(&cf_sources, compat, split_bad, Some("member access into incomplete type"));
    }
}

/// An unqualified `friend struct P;` (or `template<class T> friend struct TT;`)
/// matches only a declaration in the nearest enclosing namespace
/// (`[class.friend]`, `[dcl.type.elab]/1`). Keeping it unqualified certifies
/// when tag and befriending class move together, and refuses whenever they
/// split across namespaces — even when a `using namespace` directive makes
/// the moved tag visible to unqualified lookup.
#[test]
fn friend_forward_declarations_refuse_across_split() {
    const SRC: &str = "\
namespace legacy {
  struct P { int access(); };
  template<class T> struct TT { int access(); };
  // cut
  struct Host {
    friend struct P;
    template<class T> friend struct TT;
  private:
    int secret = 42;
  };
}
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let op = opening(fe, "main.cpp", "legacy");
            let tu = NsRef::Real(ast.tu);
            let acme = ast.symbols().intern("acme");
            let legacy = ast.symbols().intern("legacy");

            let friend_p = ref_at(
                fe,
                loc_in(fe, SRC, "friend struct P;", "friend struct "),
                RefRole::Elaborated,
                "friend P",
            );
            let friend_tt = ref_at(
                fe,
                loc_in(
                    fe,
                    SRC,
                    "template<class T> friend struct TT;",
                    "template<class T> friend struct ",
                ),
                RefRole::Elaborated,
                "friend TT",
            );

            // Positive control: whole-opening move keeps both in `acme`.
            let whole = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[op],
                acme,
                &[],
            )
            .unwrap();
            assert_eq!(
                respell_admissible(&whole, friend_p, 0, tu, false),
                Ok(vec![]),
                "c{compat}: whole-opening friend struct P must certify"
            );
            assert_eq!(
                respell_admissible(&whole, friend_tt, 0, tu, false),
                Ok(vec![]),
                "c{compat}: whole-opening friend template TT must certify"
            );

            // Split: P/TT move to acme, Host stays in legacy (with and without
            // `using namespace ::acme;`).
            let cut = loc_in(fe, SRC, "  // cut", "");
            let acme_path = [acme];
            let legacy_path = [legacy];
            let udir_acme = [AddedUsingDirective {
                at: cut,
                written: &acme_path,
                rooted: true,
                target: &acme_path,
                at_boundary: Some(BoundarySide::StartsSegment),
            }];
            let udir_legacy = [AddedUsingDirective {
                at: cut,
                written: &legacy_path,
                rooted: true,
                target: &legacy_path,
                at_boundary: Some(BoundarySide::StartsSegment),
            }];

            for (desc, first_side, second_side, added) in [
                ("moved tags + retained Host", SplitSide::Moved, SplitSide::Retained, &[][..]),
                (
                    "moved tags + retained Host + using acme",
                    SplitSide::Moved,
                    SplitSide::Retained,
                    &udir_acme[..],
                ),
                ("retained tags + moved Host", SplitSide::Retained, SplitSide::Moved, &[][..]),
                (
                    "retained tags + moved Host + using legacy",
                    SplitSide::Retained,
                    SplitSide::Moved,
                    &udir_legacy[..],
                ),
            ] {
                let split = cut_two_segments(fe, SRC, "  // cut", first_side, second_side, added);
                assert_eq!(
                    respell_admissible(&split, friend_p, 0, tu, false),
                    Err(R::QualifierUnstable),
                    "c{compat} {desc}: friend struct P must refuse"
                );
                assert_eq!(
                    respell_admissible(&split, friend_tt, 0, tu, false),
                    Err(R::QualifierUnstable),
                    "c{compat} {desc}: friend template TT must refuse"
                );
            }
        });

        let split_friend_bad = "\
namespace acme {
  struct P { int access(); };
}
namespace legacy {
  using namespace acme;
  struct Host {
    friend struct P;
  private:
    int secret = 42;
  };
}
int acme::P::access() {
  legacy::Host h;
  return h.secret;
}
int main() { return acme::P{}.access() == 42 ? 0 : 1; }
";
        clang(&sources, compat, split_friend_bad, Some("is a private member of"));
    }
}

/// Block-scope (`void f() { struct P; }`) and class-member standalone tag
/// forward declarations do not name or redeclare a namespace member
/// (`[basic.scope.pdecl]`, `[dcl.type.elab]/1`, `[class.name]`). They must
/// refuse both keeping unqualified and adding any qualifier.
#[test]
fn block_scope_and_member_tag_forward_declarations_refuse() {
    const SRC: &str = "\
namespace legacy {
  struct P;
  struct P { int x; };

  void f() {
    struct P;
    struct P;
  }

  void g() {
    enum E : int;
    enum E : int;
  }

  struct Outer {
    struct Inner;
    struct Inner;
    struct Inner { int z; };
  };
}
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let op = opening(fe, "main.cpp", "legacy");
            let acme = ast.symbols().intern("acme");
            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[op],
                acme,
                &[],
            )
            .unwrap();
            let tu = NsRef::Real(ast.tu);
            let acme_ns = NsRef::New(0);

            // First block-scope `struct P;` introduces a local class (`[basic.scope.pdecl]`):
            // no written-reference row naming `legacy::P`.
            let first_local_p = loc_nth(fe, SRC, "    struct P;", 0, "    struct ");
            assert!(
                !has_ref_at(fe, first_local_p),
                "c{compat}: first block-scope struct P; declares a local class, not legacy::P"
            );

            for (loc, label) in [
                (loc_nth(fe, SRC, "    struct P;", 1, "    struct "), "block-scope struct P"),
                (loc_nth(fe, SRC, "    enum E : int;", 1, "    enum "), "block-scope enum E"),
                (loc_nth(fe, SRC, "    struct Inner;", 1, "    struct "), "member struct Inner"),
            ] {
                let id = ref_at(fe, loc, RefRole::Elaborated, label);
                assert_eq!(
                    respell_admissible(&session, id, 0, tu, false),
                    Err(R::NotNamespaceMember),
                    "c{compat} {label}: keeping unqualified must refuse"
                );
                assert_eq!(
                    respell_admissible(&session, id, 0, acme_ns, false),
                    Err(R::DeclaratorId),
                    "c{compat} {label}: qualifying must refuse with DeclaratorId"
                );
                assert_eq!(
                    respell_admissible(&session, id, 0, tu, true),
                    Err(R::DeclaratorId),
                    "c{compat} {label}: rooting must refuse with DeclaratorId"
                );
            }
        });

        let block_bad = "\
namespace acme {
  struct P { int x = 7; };
  int f() {
    struct P;
    struct P;
    P *p = nullptr;
    return p ? p->x : 0;
  }
}
int main() { return acme::f(); }
";
        clang(&sources, compat, block_bad, Some("member access into incomplete type"));
    }
}
