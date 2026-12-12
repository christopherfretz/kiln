//! WP-5192: moved tags in elaborated type-specifiers and opaque enum
//! declarations ([dcl.type.elab], [basic.lookup.elab], [dcl.enum]).

use kiln_ast::names::DeclName;
use kiln_driver::{
    AddedUsingDirective, OpeningWrapSegment, SplitSide, respell_admissible,
    respell_admissible_projected,
};
use kiln_source::Loc;

use super::member::clang;
use super::*;

fn file_loc(fe: &FrontEnd<'_, '_>, opening: DeclId, offset: usize) -> Loc {
    let (file, _) = fe.sm.offset_of(fe.ast.decls.get(opening).loc()).unwrap();
    fe.sm.loc(file, u32::try_from(offset).unwrap())
}

fn written_row(fe: &FrontEnd<'_, '_>, at: Loc, role: RefRole) -> WrittenRefId {
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, row)| (row.role == role && row.range.lo == at).then_some(id))
        .unwrap_or_else(|| panic!("missing {role:?} row at {at:?}"))
}

fn split_before_class<'a>(
    fe: &'a FrontEnd<'_, '_>,
    opening: DeclId,
    source: &str,
) -> RequalSession<'a, 'static> {
    let cut = file_loc(fe, opening, source.find("struct S {").unwrap());
    let segments = [
        OpeningWrapSegment { opening, start: None, end: Some(cut), side: SplitSide::Moved },
        OpeningWrapSegment { opening, start: Some(cut), end: None, side: SplitSide::Retained },
    ];
    RequalSession::with_split_segments(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[opening],
        &segments,
        fe.ast.symbols().intern("acme"),
        &[],
    )
    .unwrap()
}

fn assert_moved_tag(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
) -> NsRef {
    let acme = fe.ast.symbols().intern("acme");
    let owner = session.projected_ref_owner(row).unwrap();
    assert!(matches!(owner, NsRef::New(_)));
    assert_eq!(session.projected_namespace(owner).unwrap().name, Some(acme));
    assert_eq!(session.tag_refusal_at(fe.ast.written_refs.get(row).range.lo), Ok(None));
    for rooted in [false, true] {
        assert_eq!(respell_admissible_projected(session, row, 0, rooted).unwrap(), [acme]);
    }
    owner
}

#[test]
fn elaborated_enum_of_a_retained_class_follows_the_moved_definition() {
    let header = "#pragma once
namespace legacy {
enum Flag { On = 1 };
struct S {
  enum Flag get() const { return On; }
};
}
";
    let main = "#include \"lookup.h\"\nint main() { return legacy::S().get() - 1; }\n";
    let edited = header
        .replacen("namespace legacy", "namespace acme", 1)
        .replace("struct S {", "}\nnamespace legacy {\nstruct S {")
        .replace("enum Flag get()", "enum acme::Flag get()")
        .replace("return On;", "return acme::On;");
    for compat in ["19", "22"] {
        let src = Sources::new(header, main);
        src.check(compat, |fe| {
            let moved = opening(fe, "lookup.h", "legacy");
            let session = split_before_class(fe, moved, header);
            let at = file_loc(fe, moved, header.find("Flag get").unwrap());
            let row = written_row(fe, at, RefRole::Type);
            assert_moved_tag(fe, &session, row);
        });
        clang(&src, compat, main, None);
        std::fs::write(src.0.join("lookup.h"), &edited).unwrap();
        clang(&src, compat, main, None);
    }
}

#[test]
fn elaborated_class_ignores_the_non_type_and_rejects_a_different_tag() {
    let header = "namespace legacy {
struct Node { int n; };
int Node = 29;
namespace wrong { struct Node { int n; }; }
struct S {
  struct Node get() const { return {7}; }
};
}

";
    let main = "#include \"lookup.h\"
static_assert(__is_same(decltype(legacy::S{}.get()), struct legacy::Node), \"wrong class\");
int main() { return legacy::S{}.get().n - 7; }
";
    let edited_main = main.replace("struct legacy::Node", "struct acme::Node");
    let edited_header = header
        .replacen("namespace legacy", "namespace acme", 1)
        .replace("struct S {", "}\nnamespace legacy {\nstruct S {")
        .replace("struct Node get()", "struct acme::Node get()");
    for compat in ["19", "22"] {
        let src = Sources::new(header, main);
        src.check(compat, |fe| {
            let moved = opening(fe, "lookup.h", "legacy");
            let session = split_before_class(fe, moved, header);
            let at = file_loc(fe, moved, header.find("Node get").unwrap());
            let row = written_row(fe, at, RefRole::Type);
            let owner = assert_moved_tag(fe, &session, row);

            let wrong = opening(fe, "lookup.h", "wrong");
            let name = DeclName::ident(fe.ast.symbols().intern("Node"));
            let wrong_class = fe.ast.lookup_local(wrong, name).iter().next().unwrap();
            let target = session.projected_owner(wrong_class).unwrap();
            assert_ne!(owner, target);
            assert_eq!(session.projected_namespace(target).unwrap().parent, Some(owner));
            assert_eq!(
                respell_admissible(&session, row, 0, target, true),
                Err(RequalReason::QualifierUnstable),
                "c{compat}"
            );
        });
        clang(&src, compat, main, None);
        let file = src.0.join("lookup.h");
        std::fs::write(&file, &edited_header).unwrap();
        clang(&src, compat, &edited_main, None);
        std::fs::write(&file, edited_header.replace("acme::Node get", "acme::wrong::Node get"))
            .unwrap();
        clang(&src, compat, &edited_main, Some("wrong class"));
    }
}

#[test]
fn a_moved_introducer_has_no_independent_tag_before_the_use() {
    let src = "namespace alternate { struct X {}; }
namespace legacy { void intro(struct X*); }
namespace legacy {
  struct S { struct X* value; };
  static_assert(!__is_same(decltype(S::value), alternate::X*), \"wrong class\");
}
namespace legacy { struct X {}; }
int main() { return 0; }
";
    let sources = Sources::new("", src);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let mut openings = fe.ast.namespace_defs().filter(|def| {
                fe.ast.decls.get(def.decl).name().as_ident()
                    == Some(fe.ast.symbols().intern("legacy"))
            });
            let first = openings.next().unwrap().decl;
            let late = openings.last().unwrap().decl;
            let at = |needle| file_loc(fe, first, src.find(needle).unwrap());
            let alternate = [fe.ast.symbols().intern("alternate")];
            let added = [AddedUsingDirective {
                at: at("void intro"),
                written: &alternate,
                rooted: true,
                target: &alternate,
                at_boundary: None,
            }];
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[first, late],
                fe.ast.symbols().intern("acme"),
                &added,
            )
            .unwrap();
            let intro = at("X*);");
            assert_eq!(session.tag_refusal_at(intro), Ok(Some(RequalReason::DeclaresTag)));
            let at = at("X* value");
            let row = written_row(fe, at, RefRole::Type);
            assert_eq!(session.tag_refusal_at(at), Ok(Some(RequalReason::FindsMovedTag)));
            assert_eq!(
                respell_admissible_projected(&session, row, 0, true),
                Err(RequalReason::FindsMovedTag),
                "c{compat}"
            );
        });
        clang(&sources, compat, src, None);
        let edited = src
            .replace(
                "namespace legacy { void intro",
                "namespace acme { using namespace ::alternate; void intro",
            )
            .replace("struct S { struct X* value;", "struct S { struct ::acme::X* value;")
            .replace("namespace legacy { struct X {}; }", "namespace acme { struct X {}; }");
        clang(&sources, compat, &edited, Some("wrong class"));
    }
}

#[test]
fn opaque_enum_redeclaration_is_not_an_elaborated_type_use() {
    let src = "namespace legacy {
  enum Flag : int;
  enum Flag : int;
  enum Flag read() { return {}; }
  enum Flag : int { On = 1 };
}
int main() { return legacy::On - 1 + legacy::read(); }
";
    let sources = Sources::new("", src);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let moved = opening(fe, "main.cpp", "legacy");
            let offset = src.rfind("Flag : int;").unwrap();
            let at = file_loc(fe, moved, offset);
            let row = written_row(fe, at, RefRole::Elaborated);
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[moved],
                fe.ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            assert_eq!(session.tag_refusal_at(at), Ok(None));
            assert_eq!(
                respell_admissible_projected(&session, row, 0, true),
                Err(RequalReason::DeclaratorId),
                "c{compat}"
            );
            let use_at = file_loc(fe, moved, src.find("Flag read").unwrap());
            let use_row = written_row(fe, use_at, RefRole::Type);
            assert_moved_tag(fe, &session, use_row);
        });
        clang(&sources, compat, src, None);
        let edited =
            src.replace("legacy", "acme").replace("enum Flag read", "enum acme::Flag read");
        clang(&sources, compat, &edited, None);
        let at = edited.rfind("Flag : int;").unwrap();
        let qualified = format!("{}::acme::{}", &edited[..at], &edited[at..]);
        clang(&sources, compat, &qualified, Some("cannot have a nested name specifier"));
    }
}
