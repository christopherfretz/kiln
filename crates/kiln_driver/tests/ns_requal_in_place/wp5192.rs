//! Elaborated-type-specifier tags (`[dcl.type.elab]`, `[dcl.enum]/3`) in
//! namespaces created by a split projection (`NsRef::New`).

use kiln_ast::decl::DeclKind;
use kiln_driver::{
    AddedUsingDirective, OpeningWrapSegment, SplitSide, respell_admissible,
    respell_admissible_projected,
};
use kiln_source::Loc;

use super::member::clang;
use super::*;

use RequalReason as R;

fn at(fe: &FrontEnd<'_, '_>, source: &str, needle: &str) -> Loc {
    let offset = u32::try_from(source.find(needle).unwrap()).unwrap();
    fe.sm.loc(fe.main_file.unwrap(), offset)
}

fn at_last(fe: &FrontEnd<'_, '_>, source: &str, needle: &str) -> Loc {
    let offset = u32::try_from(source.rfind(needle).unwrap()).unwrap();
    fe.sm.loc(fe.main_file.unwrap(), offset)
}

fn ref_at(fe: &FrontEnd<'_, '_>, loc: Loc, role: RefRole) -> WrittenRefId {
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, row)| (row.role == role && row.range.lo == loc).then_some(id))
        .unwrap_or_else(|| panic!("missing {role:?} at {loc:?}"))
}

fn decl_named(fe: &FrontEnd<'_, '_>, name: &str, kind: DeclKind) -> DeclId {
    let sym = fe.ast.symbols().intern(name);
    fe.ast
        .decls
        .ids()
        .find(|&d| {
            let decl = fe.ast.decls.get(d);
            decl.kind() == kind && decl.name().as_ident() == Some(sym)
        })
        .unwrap_or_else(|| panic!("missing {kind:?} named {name}"))
}

fn roots(fe: &FrontEnd<'_, '_>, name: &str) -> Vec<DeclId> {
    let sym = fe.ast.symbols().intern(name);
    fe.ast
        .namespace_defs()
        .filter(|d| {
            d.parent == fe.ast.tu && fe.ast.decls.get(d.decl).name().as_ident() == Some(sym)
        })
        .map(|d| d.decl)
        .collect()
}

fn cut_split<'a>(
    fe: &FrontEnd<'a, '_>,
    opening: DeclId,
    cut: Loc,
    first: SplitSide,
    added: &[AddedUsingDirective<'_>],
) -> RequalSession<'a, 'static> {
    let segments = [
        OpeningWrapSegment { opening, start: None, end: Some(cut), side: first },
        OpeningWrapSegment { opening, start: Some(cut), end: None, side: first.opposite() },
    ];
    RequalSession::with_split_segments(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[opening],
        &segments,
        fe.ast.symbols().intern("acme"),
        added,
    )
    .unwrap()
}

/// `[dcl.type.elab]`: an elaborated `enum` tag (`enum NumOccurrencesFlag`,
/// `enum legacy::cl::NumOccurrencesFlag`) whose enumeration moves into a
/// projected `NsRef::New` namespace in a cut split certifies when qualified
/// from a retained opening or respelled from the old namespace path.
#[test]
fn elaborated_enum_tag_in_cut_split_certifies() {
    let cut_source = "\
namespace legacy {
  namespace cl {
    enum NumOccurrencesFlag { Optional = 0x01, ZeroOrMore = 0x02 };
    struct Option {
      enum NumOccurrencesFlag getNumOccurrencesFlag() const { return Optional; }
    };
  }
}
enum legacy::cl::NumOccurrencesFlag read_flag(const legacy::cl::Option &o) {
  return o.getNumOccurrencesFlag();
}
";
    let cut_files = Sources::new("", cut_source);
    for compat in ["19", "22"] {
        cut_files.check(compat, |fe| {
            let ast = fe.ast;
            let sym = |s| ast.symbols().intern(s);
            let legacy = opening(fe, "main.cpp", "legacy");
            let cl = opening(fe, "main.cpp", "cl");
            let cut = at(fe, cut_source, "struct Option");
            let seg = |op, start, end, side| OpeningWrapSegment { opening: op, start, end, side };
            let segments = [
                seg(legacy, None, Some(cut), SplitSide::Moved),
                seg(legacy, Some(cut), None, SplitSide::Retained),
                seg(cl, None, Some(cut), SplitSide::Moved),
                seg(cl, Some(cut), None, SplitSide::Retained),
            ];
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[legacy],
                &segments,
                sym("acme"),
                &[],
            )
            .unwrap();
            let flag_enum = decl_named(fe, "NumOccurrencesFlag", DeclKind::Enum);
            let moved_cl = session.projected_owner(flag_enum).unwrap();
            assert!(matches!(moved_cl, NsRef::New(_)), "{compat}: {moved_cl:?}");

            let unqual_loc = at(fe, cut_source, "NumOccurrencesFlag getNumOccurrencesFlag");
            let unqual_ref = ref_at(fe, unqual_loc, RefRole::Type);
            assert_eq!(session.tag_refusal_at(unqual_loc), Ok(None), "{compat}");
            assert_eq!(
                respell_admissible(&session, unqual_ref, 0, moved_cl, false),
                Ok(vec![sym("acme"), sym("cl")]),
                "{compat}: unqual -> acme::cl"
            );
            assert_eq!(
                respell_admissible(&session, unqual_ref, 0, moved_cl, true),
                Ok(vec![sym("acme"), sym("cl")]),
                "{compat}: unqual -> ::acme::cl"
            );
            assert_eq!(
                respell_admissible_projected(&session, unqual_ref, 0, true),
                Ok(vec![sym("acme"), sym("cl")]),
                "{compat}: projected"
            );
            // Keeping unqualified in retained `legacy::cl` must refuse because
            // the enum moved to `acme::cl`.
            assert_eq!(
                respell_admissible(&session, unqual_ref, 0, NsRef::Real(ast.tu), false),
                Err(R::QualifierUnstable),
                "{compat}: unqual must not stay unqualified"
            );

            let qual_loc = at(fe, cut_source, "NumOccurrencesFlag read_flag");
            let qual_ref = ref_at(fe, qual_loc, RefRole::Type);
            assert_eq!(
                respell_admissible(&session, qual_ref, 2, moved_cl, false),
                Ok(vec![sym("acme"), sym("cl")]),
                "{compat}: qual -> acme::cl"
            );
            assert_eq!(
                respell_admissible(&session, qual_ref, 2, moved_cl, true),
                Ok(vec![sym("acme"), sym("cl")]),
                "{compat}: qual -> ::acme::cl"
            );
        });
        let edited = cut_source
            .replacen("namespace legacy {", "namespace acme {", 1)
            .replace(
                "    struct Option {",
                "  }\n}\nnamespace legacy {\n  namespace cl {\n    struct Option {",
            )
            .replace(
                "enum NumOccurrencesFlag getNumOccurrencesFlag() const { return Optional; }",
                "enum ::acme::cl::NumOccurrencesFlag getNumOccurrencesFlag() const { return ::acme::cl::Optional; }",
            )
            .replace("enum legacy::cl::NumOccurrencesFlag", "enum ::acme::cl::NumOccurrencesFlag");
        clang(
            &cut_files,
            compat,
            &format!(
                "{edited}\nint main() {{ legacy::cl::Option o; return read_flag(o) - acme::cl::Optional; }}"
            ),
            None,
        );
    }
}

/// `[dcl.type.elab]`: whole-opening move into a projected `NsRef::New`
/// namespace certifies keeping an unqualified elaborated `enum` tag inside the
/// moved opening, qualifying it to the projected namespace, and respelling an
/// external qualified elaborated `enum` reference.
#[test]
fn elaborated_enum_tag_in_whole_opening_move_certifies() {
    let whole_source = "\
namespace legacy { namespace cl { int kept = 1; } }
namespace legacy {
  namespace cl {
    enum NumOccurrencesFlag { Optional = 0x01, ZeroOrMore = 0x02 };
    struct Option {
      enum NumOccurrencesFlag getNumOccurrencesFlag() const { return ZeroOrMore; }
    };
  }
}
enum legacy::cl::NumOccurrencesFlag inspect(const legacy::cl::Option &o) {
  return o.getNumOccurrencesFlag();
}
";
    let whole_files = Sources::new("", whole_source);
    for compat in ["19", "22"] {
        whole_files.check(compat, |fe| {
            let ast = fe.ast;
            let sym = |s| ast.symbols().intern(s);
            let [_, moved_root] = roots(fe, "legacy").try_into().unwrap();
            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[moved_root],
                sym("acme"),
                &[],
            )
            .unwrap();
            let flag_enum = decl_named(fe, "NumOccurrencesFlag", DeclKind::Enum);
            let moved_cl = session.projected_owner(flag_enum).unwrap();
            assert!(matches!(moved_cl, NsRef::New(_)), "{compat}: {moved_cl:?}");

            let unqual_loc = at(fe, whole_source, "NumOccurrencesFlag getNumOccurrencesFlag");
            let unqual_ref = ref_at(fe, unqual_loc, RefRole::Type);
            assert_eq!(session.tag_refusal_at(unqual_loc), Ok(None), "{compat}");
            assert_eq!(
                respell_admissible(&session, unqual_ref, 0, NsRef::Real(ast.tu), false),
                Ok(vec![]),
                "{compat}: keep unqualified inside moved opening"
            );
            assert_eq!(
                respell_admissible(&session, unqual_ref, 0, moved_cl, false),
                Ok(vec![sym("acme"), sym("cl")]),
                "{compat}: qualify inside moved opening"
            );
            let qual_loc = at(fe, whole_source, "NumOccurrencesFlag inspect");
            let qual_ref = ref_at(fe, qual_loc, RefRole::Type);
            assert_eq!(
                respell_admissible(&session, qual_ref, 2, moved_cl, true),
                Ok(vec![sym("acme"), sym("cl")]),
                "{compat}: qual -> ::acme::cl"
            );
        });
        let edited = whole_source
            .replace(
                "namespace legacy {\n  namespace cl {\n    enum NumOccurrencesFlag",
                "namespace acme {\n  namespace cl {\n    enum NumOccurrencesFlag",
            )
            .replace("enum legacy::cl::NumOccurrencesFlag", "enum ::acme::cl::NumOccurrencesFlag")
            .replace("const legacy::cl::Option", "const ::acme::cl::Option");
        clang(
            &whole_files,
            compat,
            &format!(
                "{edited}\nint main() {{ acme::cl::Option o; return inspect(o) - acme::cl::ZeroOrMore; }}"
            ),
            None,
        );
    }
}

/// `[dcl.type.elab]`: elaborated `struct` and `class` tags (forward declaration,
/// definition, and uses) moved into a projected `NsRef::New` namespace certify
/// for both whole-opening moves and cut splits.
#[test]
fn elaborated_struct_and_class_tags_in_projected_namespace_certify() {
    let source = "\
namespace legacy {
  struct Node;
  class Handle;
  struct Node { int value; };
  class Handle { public: int code; };
  int read_node(struct Node *p) { return p->value; }
  int read_handle(class Handle *h) { return h->code; }
}
int read_node_ext(struct legacy::Node *p) { return p->value; }
int read_handle_ext(class legacy::Handle *h) { return h->code; }
";
    let files = Sources::new("", source);
    for compat in ["19", "22"] {
        files.check(compat, |fe| {
            let ast = fe.ast;
            let sym = |s| ast.symbols().intern(s);
            let legacy = opening(fe, "main.cpp", "legacy");
            let cut = at(fe, source, "int read_node(");
            let session = cut_split(fe, legacy, cut, SplitSide::Moved, &[]);
            let node_owner =
                session.projected_owner(decl_named(fe, "Node", DeclKind::CXXRecord)).unwrap();
            let handle_owner =
                session.projected_owner(decl_named(fe, "Handle", DeclKind::CXXRecord)).unwrap();
            assert!(matches!(node_owner, NsRef::New(_)));
            assert_eq!(node_owner, handle_owner);

            for (loc, replaced, label) in [
                (at(fe, source, "Node *p) { return"), 0, "unqual Node"),
                (at(fe, source, "Handle *h) { return"), 0, "unqual Handle"),
                (at_last(fe, source, "Node *p)"), 1, "qual Node"),
                (at_last(fe, source, "Handle *h)"), 1, "qual Handle"),
            ] {
                let id = ref_at(fe, loc, RefRole::Type);
                assert_eq!(
                    respell_admissible(&session, id, replaced, node_owner, true),
                    Ok(vec![sym("acme")]),
                    "{compat}: {label}"
                );
            }
        });
        let edited = source
            .replacen("namespace legacy {", "namespace acme {", 1)
            .replace("  int read_node(", "}\nnamespace legacy {\n  int read_node(")
            .replace("struct Node *p", "struct ::acme::Node *p")
            .replace("class Handle *h", "class ::acme::Handle *h")
            .replace("struct legacy::Node", "struct ::acme::Node")
            .replace("class legacy::Handle", "class ::acme::Handle");
        clang(
            &files,
            compat,
            &format!(
                "{edited}\nint main() {{ acme::Node n{{4}}; acme::Handle h{{5}}; return (legacy::read_node(&n) + legacy::read_handle(&h) + read_node_ext(&n) + read_handle_ext(&h)) - 18; }}"
            ),
            None,
        );
    }
}

/// `[dcl.type.elab]`: non-type names (variables, functions) with the same
/// identifier in the target or enclosing namespace are ignored by elaborated
/// tag lookup (both unqualified and qualified).
#[test]
fn non_type_hiding_is_ignored_for_elaborated_tags_in_projected_namespace() {
    let source = "\
namespace legacy {
  namespace cl {
    enum Flag { On = 3 };
    int Flag = 99;
    struct Box { int x; };
    int Box() { return 88; }
  }
}
namespace legacy {
  namespace cl {
    int use_unqual() {
      enum Flag f = On;
      struct Box b{4};
      return int(f) + b.x;
    }
  }
}
int use_qual() {
  enum legacy::cl::Flag f = legacy::cl::On;
  struct legacy::cl::Box b{5};
  return int(f) + b.x;
}
";
    let files = Sources::new("", source);
    for compat in ["19", "22"] {
        files.check(compat, |fe| {
            let ast = fe.ast;
            let sym = |s| ast.symbols().intern(s);
            let [moved_root, _retained_root] = roots(fe, "legacy").try_into().unwrap();
            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[moved_root],
                sym("acme"),
                &[],
            )
            .unwrap();
            let flag = decl_named(fe, "Flag", DeclKind::Enum);
            let moved_cl = session.projected_owner(flag).unwrap();
            assert!(matches!(moved_cl, NsRef::New(_)));

            for (needle, replaced) in [
                ("Flag f = On", 0),
                ("Box b{4}", 0),
                ("Flag f = legacy::cl::On", 2),
                ("Box b{5}", 2),
            ] {
                let loc = at(fe, source, needle);
                let id = ref_at(fe, loc, RefRole::Type);
                assert_eq!(
                    respell_admissible(&session, id, replaced, moved_cl, true),
                    Ok(vec![sym("acme"), sym("cl")]),
                    "{compat}: {needle}"
                );
            }
        });
        let edited = source
            .replacen("namespace legacy {", "namespace acme {", 1)
            .replace("enum Flag f = On;", "enum ::acme::cl::Flag f = ::acme::cl::On;")
            .replace("struct Box b{4};", "struct ::acme::cl::Box b{4};")
            .replace("legacy::cl::", "::acme::cl::");
        clang(
            &files,
            compat,
            &format!(
                "{edited}\nint main() {{ return (legacy::cl::use_unqual() + use_qual()) - 15; }}"
            ),
            None,
        );
    }
}

/// `[dcl.enum]/3`: an opaque enum redeclaration certifies when it moves
/// together with its definition into the same `NsRef::New` namespace, refuses
/// adding a qualifier (`DeclaratorId`), and refuses when a split separates the
/// opaque declaration from its definition (even with an added using-directive).
#[test]
fn opaque_enum_declaration_vs_use_in_projected_namespace() {
    let source = "\
namespace legacy {
  enum Mode : int;
  enum Mode : int;
  enum Mode : int { Fast = 7 };
  enum Mode pick() { return Fast; }
}
namespace legacy { int kept = 0; }
";
    let files = Sources::new("", source);
    for compat in ["19", "22"] {
        files.check(compat, |fe| {
            let ast = fe.ast;
            let sym = |s| ast.symbols().intern(s);
            let tu = NsRef::Real(ast.tu);
            let [first_root, _second_root] = roots(fe, "legacy").try_into().unwrap();

            // 1. All declarations of `Mode` move together to `acme`.
            let together = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[first_root],
                sym("acme"),
                &[],
            )
            .unwrap();
            let mode_owner =
                together.projected_owner(decl_named(fe, "Mode", DeclKind::Enum)).unwrap();
            assert!(matches!(mode_owner, NsRef::New(_)));

            let second_opaque = ref_at(fe, at_last(fe, source, "Mode : int;"), RefRole::Elaborated);
            let enum_use = ref_at(fe, at(fe, source, "Mode pick()"), RefRole::Type);
            // Keeping the opaque redeclaration unqualified in `acme` certifies.
            assert_eq!(
                respell_admissible(&together, second_opaque, 0, tu, false),
                Ok(vec![]),
                "{compat}"
            );
            // Adding a qualifier to an opaque enum declaration is ill-formed ([dcl.enum]/3).
            assert_eq!(
                respell_admissible(&together, second_opaque, 0, mode_owner, false),
                Err(R::DeclaratorId),
                "{compat}: qualified opaque enum must refuse"
            );
            // Elaborated use `enum Mode pick()` certifies both unqualified and qualified to `acme`.
            assert_eq!(
                respell_admissible(&together, enum_use, 0, tu, false),
                Ok(vec![]),
                "{compat}"
            );
            assert_eq!(
                respell_admissible(&together, enum_use, 0, mode_owner, true),
                Ok(vec![sym("acme")]),
                "{compat}: qualified enum use"
            );

            // 2. Cut split separating the first `enum Mode : int;` (retained)
            //    from the second `enum Mode : int;` and definition (moved) —
            //    even with `using namespace legacy;` in `acme`!
            let cut = at_last(fe, source, "enum Mode : int;");
            let legacy_sym = [sym("legacy")];
            let added = AddedUsingDirective {
                at: cut,
                written: &legacy_sym,
                rooted: true,
                target: &legacy_sym,
                guard: false,
                at_boundary: Some(kiln_driver::BoundarySide::StartsSegment),
            };
            let split = cut_split(fe, first_root, cut, SplitSide::Retained, &[added]);
            assert_eq!(
                respell_admissible(&split, second_opaque, 0, tu, false),
                Err(R::QualifierUnstable),
                "{compat}: split opaque enum redeclaration must refuse"
            );
            assert_eq!(
                respell_admissible(&split, enum_use, 0, tu, false),
                Err(R::QualifierUnstable),
                "{compat}: use of split enum must refuse"
            );
        });

        let together_edited = source.replacen("namespace legacy {", "namespace acme {", 1);
        clang(
            &files,
            compat,
            &format!("{together_edited}\nint main() {{ return acme::pick() - acme::Fast; }}"),
            None,
        );
        // Verify clang confirms splitting `enum Mode : int;` creates a distinct entity.
        let split_probe = "\
template<class A, class B> struct Same { static constexpr bool value = false; };
template<class A> struct Same<A, A> { static constexpr bool value = true; };
namespace legacy { enum Mode : int; }
namespace acme {
  using namespace ::legacy;
  enum Mode : int;
  enum Mode : int { Fast = 7 };
}
static_assert(Same<legacy::Mode, acme::Mode>::value);
int main() { return 0; }
";
        clang(&files, compat, split_probe, Some("static assertion failed"));
    }
}

/// `[dcl.type.elab]`: refuses when the projected spelling would find a
/// different tag visible in an enclosing scope (`::Color`).
#[test]
fn elaborated_tag_refuses_different_entity_in_enclosing_scope() {
    let diff_source = "\
enum Color { Global = 9 };
namespace legacy {
  enum Color { Local = 2 };
  enum Color get() { return Local; }
}
";
    let diff_files = Sources::new("", diff_source);
    for compat in ["19", "22"] {
        diff_files.check(compat, |fe| {
            let ast = fe.ast;
            let sym = |s| ast.symbols().intern(s);
            let legacy = opening(fe, "main.cpp", "legacy");
            let cut = at(fe, diff_source, "enum Color get()");
            let session = cut_split(fe, legacy, cut, SplitSide::Retained, &[]);
            let color_use = ref_at(fe, at(fe, diff_source, "Color get()"), RefRole::Type);
            // Unqualified in `acme` would find global `::Color` (different entity).
            assert_eq!(
                respell_admissible(&session, color_use, 0, NsRef::Real(ast.tu), false),
                Err(R::QualifierUnstable),
                "{compat}: must refuse finding ::Color"
            );
            // Qualifying to `acme` (which does not contain `Color`) must refuse.
            let get_owner =
                session.projected_owner(decl_named(fe, "get", DeclKind::Function)).unwrap();
            assert!(matches!(get_owner, NsRef::New(_)));
            assert_eq!(
                respell_admissible(&session, color_use, 0, get_owner, true),
                Err(R::QualifierUnstable),
                "{compat}: must refuse acme::Color"
            );
            // Qualifying back to retained `legacy` certifies.
            assert_eq!(
                respell_admissible(&session, color_use, 0, NsRef::Real(legacy), true),
                Ok(vec![sym("legacy")]),
                "{compat}: ::legacy::Color certifies"
            );
        });
        let wrong_edited = diff_source
            .replace("  enum Color get()", "}\nnamespace acme {\n  enum Color get()")
            .replace("return Local;", "return legacy::Local;");
        clang(
            &diff_files,
            compat,
            &format!("{wrong_edited}\nint main() {{ return 0; }}"),
            Some("cannot initialize return object"),
        );
    }
}

/// `[dcl.type.elab]`, `[basic.lookup.elab]/2`: refuses when a forward class
/// declaration (`struct S;`) or unqualified `friend struct S;` moves across a
/// split while the original `struct S` stays in `legacy` (even with
/// `using namespace ::legacy;` added in `acme`).
#[test]
fn elaborated_tag_refuses_new_entity_for_split_forward_and_friend_decls() {
    let new_entity_source = "\
namespace legacy {
  struct S { int x; };
  struct S;
  class Host {
    int secret = 11;
    friend struct S;
  };
}
";
    let new_entity_files = Sources::new("", new_entity_source);
    for compat in ["19", "22"] {
        new_entity_files.check(compat, |fe| {
            let ast = fe.ast;
            let sym = |s| ast.symbols().intern(s);
            let tu = NsRef::Real(ast.tu);
            let legacy = opening(fe, "main.cpp", "legacy");
            let cut = at(fe, new_entity_source, "struct S;");
            let legacy_sym = [sym("legacy")];
            let added = AddedUsingDirective {
                at: cut,
                written: &legacy_sym,
                rooted: true,
                target: &legacy_sym,
                guard: false,
                at_boundary: Some(kiln_driver::BoundarySide::StartsSegment),
            };
            let session = cut_split(fe, legacy, cut, SplitSide::Retained, &[added]);
            let fwd_ref =
                ref_at(fe, at(fe, new_entity_source, "S;\n  class Host"), RefRole::Elaborated);
            let friend_ref = ref_at(fe, at(fe, new_entity_source, "S;\n  };"), RefRole::Elaborated);

            // Split forward declaration `struct S;` must refuse unqualified and qualified.
            assert!(
                matches!(
                    respell_admissible(&session, fwd_ref, 0, tu, false),
                    Err(R::QualifierUnstable | R::NoEvidence)
                ),
                "{compat}: split struct S; must refuse"
            );
            assert_eq!(
                respell_admissible(&session, fwd_ref, 0, NsRef::Real(legacy), true),
                Err(R::DeclaratorId),
                "{compat}: qualified struct S; must refuse"
            );
            // Unqualified `friend struct S;` in `acme` with `using namespace ::legacy;`
            // would declare a new `acme::S` instead of befriending `legacy::S`.
            assert_eq!(
                respell_admissible(&session, friend_ref, 0, tu, false),
                Err(R::QualifierUnstable),
                "{compat}: unqualified friend struct S; in acme must refuse"
            );
            // Qualifying `friend struct ::legacy::S;` certifies when `S` stays in `legacy`.
            let host_cut = at(fe, new_entity_source, "class Host");
            let host_added = AddedUsingDirective {
                at: host_cut,
                written: &legacy_sym,
                rooted: true,
                target: &legacy_sym,
                guard: false,
                at_boundary: Some(kiln_driver::BoundarySide::StartsSegment),
            };
            let host_session = cut_split(fe, legacy, host_cut, SplitSide::Retained, &[host_added]);
            assert_eq!(
                respell_admissible(&host_session, friend_ref, 0, tu, false),
                Err(R::QualifierUnstable),
                "{compat}: unqualified friend struct S; across namespaces must refuse"
            );
            assert_eq!(
                respell_admissible(&host_session, friend_ref, 0, NsRef::Real(legacy), true),
                Ok(vec![sym("legacy")]),
                "{compat}: qualified friend struct ::legacy::S; certifies"
            );
        });
        let friend_unqual = "\
namespace legacy { struct S; }
namespace acme {
  using namespace ::legacy;
  class Host {
    int secret = 11;
    friend struct S;
  };
}
namespace legacy { struct S { static int read(acme::Host &h) { return h.secret; } }; }
int main() { acme::Host h; return legacy::S::read(h) - 11; }
";
        clang(&new_entity_files, compat, friend_unqual, Some("private member"));
        clang(
            &new_entity_files,
            compat,
            &friend_unqual.replace("friend struct S;", "friend struct ::legacy::S;"),
            None,
        );
    }
}

/// `[dcl.type.elab]`: a tag declared only by a moved elaborated-type-specifier
/// (`void add(struct Newly *);`) refuses with `DeclaresTag` / `FindsMovedTag`,
/// and uses preceding an ordinary `struct Newly {};` also refuse when an added
/// using-directive can hijack `add`, whereas uses after `struct Newly {};`
/// certify.
#[test]
fn elaborated_declared_tag_moved_to_projected_namespace_refuses() {
    let elab_decl_source = "\
namespace decoy { struct Newly {}; }
namespace legacy {
  void add(struct Newly *);
  void finds(struct Newly *);
}
namespace legacy { int kept = 0; }
";
    let elab_files = Sources::new("", elab_decl_source);
    for compat in ["19", "22"] {
        elab_files.check(compat, |fe| {
            let ast = fe.ast;
            let sym = |s| ast.symbols().intern(s);
            let tu = NsRef::Real(ast.tu);
            let [moved_root, _kept_root] = roots(fe, "legacy").try_into().unwrap();
            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[moved_root],
                sym("acme"),
                &[],
            )
            .unwrap();
            let add_loc = at(fe, elab_decl_source, "Newly *);");
            let finds_loc = at_last(fe, elab_decl_source, "Newly *);");
            let finds_ref = ref_at(fe, finds_loc, RefRole::Type);
            let moved_ns =
                session.projected_owner(decl_named(fe, "add", DeclKind::Function)).unwrap();
            assert!(matches!(moved_ns, NsRef::New(_)));

            assert_eq!(session.tag_refusal_at(add_loc), Ok(Some(R::DeclaresTag)), "{compat}");
            assert_eq!(session.tag_refusal_at(finds_loc), Ok(Some(R::FindsMovedTag)), "{compat}");
            assert_eq!(
                respell_admissible(&session, finds_ref, 0, moved_ns, true),
                Err(R::FindsMovedTag),
                "{compat}: qualifying finds of moved elaborated-declared tag must refuse"
            );
            assert_eq!(
                respell_admissible(&session, finds_ref, 0, tu, false),
                Err(R::NoEvidence),
                "{compat}: keeping finds unqualified of moved elaborated-declared tag must refuse"
            );
        });
    }

    let hijacked_source = "\
namespace decoy { struct Newly {}; }
namespace legacy {
  void add(struct Newly *);
  void finds(struct Newly *);
  struct Newly {};
  void after_def(struct Newly *);
}
namespace legacy { int kept = 0; }
";
    let hijacked_files = Sources::new("", hijacked_source);
    for compat in ["19", "22"] {
        hijacked_files.check(compat, |fe| {
            let ast = fe.ast;
            let sym = |s| ast.symbols().intern(s);
            let [moved_root, _kept_root] = roots(fe, "legacy").try_into().unwrap();
            let decoy_sym = [sym("decoy")];
            let added = AddedUsingDirective {
                at: at(fe, hijacked_source, "void add("),
                written: &decoy_sym,
                rooted: true,
                target: &decoy_sym,
                guard: false,
                at_boundary: None,
            };
            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[moved_root],
                sym("acme"),
                &[added],
            )
            .unwrap();
            let moved_ns =
                session.projected_owner(decl_named(fe, "add", DeclKind::Function)).unwrap();
            let finds_ref =
                ref_at(fe, at(fe, hijacked_source, "Newly *);\n  struct Newly"), RefRole::Type);
            let after_ref = ref_at(fe, at_last(fe, hijacked_source, "Newly *);"), RefRole::Type);

            assert!(
                respell_admissible(&session, finds_ref, 0, moved_ns, true).is_err(),
                "{compat}: finds before ordinary def must refuse when add is elaborated-declared"
            );
            assert_eq!(
                respell_admissible(&session, after_ref, 0, moved_ns, true),
                Ok(vec![sym("acme")]),
                "{compat}: use after ordinary struct Newly {{}} certifies"
            );
        });
    }
}

/// `[dcl.type.elab]/1`: a standalone class-template forward redeclaration
/// (`template<class T> struct TT;`) cannot gain a nested-name-specifier when
/// its namespace moves into a projected `NsRef::New` namespace.
#[test]
fn class_template_forward_redeclaration_refuses_qualification() {
    let source = "\
namespace legacy {
  template<class T> struct TT;
  template<class T> struct TT;
  template<class T> struct TT { T v; };
}
";
    let files = Sources::new("", source);
    for compat in ["19", "22"] {
        files.check(compat, |fe| {
            let ast = fe.ast;
            let sym = |s| ast.symbols().intern(s);
            let legacy = opening(fe, "main.cpp", "legacy");
            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[legacy],
                sym("acme"),
                &[],
            )
            .unwrap();
            let tt = decl_named(fe, "TT", DeclKind::ClassTemplate);
            let moved_ns = session.projected_owner(tt).unwrap();
            assert!(matches!(moved_ns, NsRef::New(_)), "{compat}: {moved_ns:?}");

            let second_tt = ref_at(fe, at_last(fe, source, "TT;"), RefRole::Elaborated);
            for rooted in [false, true] {
                assert_eq!(
                    respell_admissible(&session, second_tt, 0, moved_ns, rooted),
                    Err(R::DeclaratorId),
                    "{compat}: rooted={rooted}"
                );
            }
        });
        let qualified = "\
namespace acme {
  template<class T> struct TT;
  template<class T> struct acme::TT;
  template<class T> struct TT { T v; };
}
int main() { acme::TT<int> t{0}; return t.v; }
";
        clang(&files, compat, qualified, Some("nested name specifier"));
    }
}

/// [dcl.type.elab]/1 and [class.name]: a standalone forward redeclaration
/// keeps its name when both declarations move, but a cut can give it a
/// different target scope even if lookup could still find the old tag.
#[test]
fn standalone_forward_redeclarations_require_the_same_namespace_member() {
    let source = "\
namespace legacy {
  struct P;
  union U;
  template<class T> struct Box;
  // Second declarations
  struct P;
  union U;
  template<class T> struct Box;
  struct P { int n; };
  union U { int n; };
  template<class T> struct Box { T n; };
}
";
    let files = Sources::new("", source);
    for compat in ["19", "22"] {
        files.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = opening(fe, "main.cpp", "legacy");
            let tu = NsRef::Real(ast.tu);
            let acme = ast.symbols().intern("acme");
            let whole = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[legacy],
                acme,
                &[],
            )
            .unwrap();
            let cut = at_last(fe, source, "struct P;");
            let legacy_path = [ast.symbols().intern("legacy")];
            let added = AddedUsingDirective {
                at: cut,
                written: &legacy_path,
                rooted: true,
                target: &legacy_path,
                guard: false,
                at_boundary: Some(kiln_driver::BoundarySide::StartsSegment),
            };
            let split = cut_split(fe, legacy, cut, SplitSide::Retained, &[added]);

            for (tag, name, kind) in [
                ("P;", "P", DeclKind::CXXRecord),
                ("U;", "U", DeclKind::CXXRecord),
                ("Box;", "Box", DeclKind::ClassTemplate),
            ] {
                let row = ref_at(fe, at_last(fe, source, tag), RefRole::Elaborated);
                let owner = whole.projected_owner(decl_named(fe, name, kind)).unwrap();
                assert!(matches!(owner, NsRef::New(_)), "{compat}: {name}: {owner:?}");
                assert_eq!(
                    respell_admissible(&whole, row, 0, tu, false),
                    Ok(vec![]),
                    "{compat}: keeping {name} in a whole-opening move"
                );
                assert_eq!(
                    respell_admissible(&whole, row, 0, owner, false),
                    Err(R::DeclaratorId),
                    "{compat}: qualifying {name} must refuse"
                );
                assert_eq!(
                    respell_admissible(&split, row, 0, tu, false),
                    Err(R::QualifierUnstable),
                    "{compat}: a using-directive cannot supply {name}'s target scope"
                );
            }
        });
        let moved = source.replace("namespace legacy", "namespace acme");
        clang(
            &files,
            compat,
            &format!(
                "{moved}\nint main() {{ return acme::P{{0}}.n + acme::U{{0}}.n + acme::Box<int>{{0}}.n; }}"
            ),
            None,
        );
        let split = source.replace(
            "  // Second declarations",
            "}\nnamespace acme {\n  using namespace ::legacy;",
        );
        clang(
            &files,
            compat,
            &format!(
                "{split}\nstatic_assert(!__is_same(legacy::P, acme::P));\nstatic_assert(!__is_same(legacy::U, acme::U));\nstatic_assert(!__is_same(legacy::Box<int>, acme::Box<int>));\nint main() {{}}"
            ),
            None,
        );
    }
}

/// [dcl.type.elab]/1 and [class.name]: a block-scope forward declaration
/// is not a redeclaration of the namespace member with the same name.
#[test]
fn block_scope_forward_redeclaration_does_not_use_namespace_ownership() {
    let source = "\
namespace legacy {
  struct P { int n; };
  void f() {
    struct P;
    struct P;
  }
}
";
    let files = Sources::new("", source);
    for compat in ["19", "22"] {
        files.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = opening(fe, "main.cpp", "legacy");
            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[legacy],
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let row = ref_at(fe, at_last(fe, source, "P;"), RefRole::Elaborated);
            assert_eq!(
                respell_admissible(&session, row, 0, NsRef::Real(ast.tu), false),
                Err(R::NoEvidence),
                "{compat}: the namespace member cannot certify a local redeclaration"
            );
        });
    }
}
