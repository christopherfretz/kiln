//! WP-5191: class-scope base lookup (`[class.member.lookup]`) in
//! `NamespaceLookupAt` and split-session requalification.
//!
//! Replaces the blanket base refusal in `local_scope_clear` with the unified
//! `[class.member.lookup]` search over a class and its bases, covering:
//! - concrete bases without a shadowing member (including moved bases in a
//!   split and base-specifiers themselves before `{`),
//! - shadowing members in direct, multi-level, private, and `using`-bearing
//!   bases,
//! - dependent and incomplete bases (stay refused),
//! - injected-class-names (accessible unambiguous same-entity vs different
//!   entity, qualifier shadow, inaccessible indirect private base, ambiguity),
//! - virtual diamonds (clear, shadowed, dominated) and repeated non-virtual
//!   bases (clear and ambiguous).

use kiln_ast::decl::DeclKind;
use kiln_ast::lookup::LookupKind;
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{NamespaceLookupAt, NsCounterfactual, NsRef, NsViewError, SplitSegment};
use kiln_ast::written_refs::RefRole;
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_driver::{
    OpeningWrapSegment, RequalReason, RequalSession, SplitSide, respell_admissible,
    respell_admissible_projected,
};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use super::member::clang;
use super::*;

use RequalReason as R;

const EMPTY_MAIN: &str = "#include \"lookup.h\"\nint main() { return 0; }\n";

fn header_base(fe: &FrontEnd<'_, '_>, file: &str, ns_name: &str) -> Loc {
    let op = opening(fe, file, ns_name);
    fe.sm.entry_bounds(fe.ast.namespace_def(op).unwrap().lbrace).unwrap().0
}

fn loc_in(base: Loc, source: &str, needle: &str, plus: usize) -> Loc {
    let offset = source.find(needle).unwrap_or_else(|| panic!("missing {needle}")) + plus;
    base.with_offset(u32::try_from(offset).unwrap())
}

fn row_in(
    fe: &FrontEnd<'_, '_>,
    base: Loc,
    source: &str,
    needle: &str,
    plus: usize,
    role: RefRole,
) -> WrittenRefId {
    let loc = loc_in(base, source, needle, plus);
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == role && r.range.lo == loc).then_some(id))
        .unwrap_or_else(|| panic!("missing {role:?} row for {needle}"))
}

fn syms(fe: &FrontEnd<'_, '_>, names: &[&str]) -> Vec<Symbol> {
    names.iter().map(|n| fe.ast.symbols().intern(n)).collect()
}

fn find_ool_decl(fe: &FrontEnd<'_, '_>, kind: DeclKind, name: &str) -> DeclId {
    let sym = fe.ast.symbols().intern(name);
    let dname = DeclName::ident(sym);
    fe.ast
        .decls
        .ids()
        .find(|&d| {
            let r = fe.ast.decls.get(d);
            r.kind() == kind
                && r.name() == dname
                && fe.ast.decl_extents.rows_of(d).any(|e| e.qual.is_valid())
        })
        .unwrap_or_else(|| panic!("missing out-of-line {kind:?} {name}"))
}

fn find_decl(fe: &FrontEnd<'_, '_>, kind: DeclKind, name: &str) -> DeclId {
    let sym = fe.ast.symbols().intern(name);
    let dname = DeclName::ident(sym);
    fe.ast
        .decls
        .ids()
        .find(|&d| {
            let r = fe.ast.decls.get(d);
            r.kind() == kind && r.name() == dname && fe.ast.definition(d).unwrap_or(d) == d
        })
        .unwrap_or_else(|| panic!("missing {kind:?} {name}"))
}

fn split_at<'a>(
    fe: &'a FrontEnd<'_, '_>,
    base: Loc,
    source: &str,
    file: &str,
    cut_needle: &str,
) -> RequalSession<'a, 'static> {
    let op = opening(fe, file, "legacy");
    let cut = loc_in(base, source, cut_needle, 0);
    let segments = [
        OpeningWrapSegment { opening: op, start: None, end: Some(cut), side: SplitSide::Moved },
        OpeningWrapSegment { opening: op, start: Some(cut), end: None, side: SplitSide::Retained },
    ];
    RequalSession::with_split_segments(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[op],
        &segments,
        fe.ast.symbols().intern("acme"),
        &[],
    )
    .expect("split session")
}

fn split_lookup_at<'a>(
    fe: &'a FrontEnd<'_, '_>,
    base: Loc,
    source: &str,
    file: &str,
    cut_needle: &str,
) -> NamespaceLookupAt<'a, 'static> {
    let op = opening(fe, file, "legacy");
    let cut = loc_in(base, source, cut_needle, 0);
    NamespaceLookupAt::with_split_segments(
        fe.ast,
        fe.sm,
        &[
            SplitSegment { opening: op, start: None, end: Some(cut), side: SplitSide::Moved },
            SplitSegment { opening: op, start: Some(cut), end: None, side: SplitSide::Retained },
        ],
        fe.ast.symbols().intern("acme"),
        &[],
    )
    .expect("split lookup")
}

// ---------------------------------------------------------------------------
// g16: class with base scope
// ---------------------------------------------------------------------------

const G16_HEADER: &str = "#pragma once\n\
namespace legacy {\n\
struct Ref { int v; };\n\
struct Base { int b = 0; };\n\
struct User : Base {\n\
  Ref get() const { return Ref{b + 1}; }\n\
};\n\
struct Plain {\n\
  Ref get() const { return Ref{2}; }\n\
};\n\
}\n";

const G16_MAIN: &str = "#include \"lookup.h\"\n\
int main() {\n\
  legacy::User u;\n\
  legacy::Plain p;\n\
  return (u.get().v == 1 && p.get().v == 2) ? 0 : 1;\n\
}\n";

const G16_EDITED: &str = "\
#include <type_traits>
namespace acme {
struct Ref { int v; };
struct Base { int b = 0; };
}
namespace legacy {
struct User : acme::Base {
  acme::Ref get() const { return acme::Ref{b + 1}; }
};
struct Plain {
  acme::Ref get() const { return acme::Ref{2}; }
};
}
static_assert(std::is_base_of_v<acme::Base, legacy::User>);
int main() {
  legacy::User u;
  legacy::Plain p;
  return (u.get().v == 1 && p.get().v == 2) ? 0 : 1;
}
";

const G16_UNEDITED_BAD: &str = "\
namespace acme {
struct Ref { int v; };
struct Base { int b = 0; };
}
namespace legacy {
struct User : Base {
  Ref get() const { return Ref{b + 1}; }
};
}
int main() { return 0; }
";

#[test]
fn g16_class_with_base_scope_certifies_and_runs() {
    let sources = Sources::new(G16_HEADER, G16_MAIN);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let hdr = header_base(fe, "lookup.h", "legacy");
            let session = split_at(fe, hdr, G16_HEADER, "lookup.h", "struct User : Base");
            let acme = syms(fe, &["acme"]);
            let tu = NsRef::Real(fe.ast.tu);

            let base_ref = row_in(fe, hdr, G16_HEADER, "struct User : Base", 14, RefRole::Base);
            let user_ret = row_in(
                fe,
                hdr,
                G16_HEADER,
                "Ref get() const { return Ref{b + 1}; }",
                0,
                RefRole::Type,
            );
            let user_body = row_in(fe, hdr, G16_HEADER, "return Ref{b + 1};", 7, RefRole::Type);
            let plain_ret =
                row_in(fe, hdr, G16_HEADER, "Ref get() const { return Ref{2}; }", 0, RefRole::Type);
            let plain_body = row_in(fe, hdr, G16_HEADER, "return Ref{2};", 7, RefRole::Type);

            for (label, id) in [
                ("User : Base", base_ref),
                ("User::get return Ref", user_ret),
                ("User::get body Ref", user_body),
                ("Plain::get return Ref", plain_ret),
                ("Plain::get body Ref", plain_body),
            ] {
                assert_eq!(
                    respell_admissible_projected(&session, id, 0, false),
                    Ok(acme.clone()),
                    "{compat}, {label} unrooted"
                );
                assert_eq!(
                    respell_admissible_projected(&session, id, 0, true),
                    Ok(acme.clone()),
                    "{compat}, {label} rooted"
                );
                assert_eq!(
                    respell_admissible(&session, id, 0, tu, false),
                    Err(R::QualifierUnstable),
                    "{compat}, {label} unchanged must refuse"
                );
            }
        });
        clang(&sources, compat, G16_EDITED, None);
        clang(&sources, compat, G16_UNEDITED_BAD, Some("error"));
    }
}

// ---------------------------------------------------------------------------
// Direct base member shadow vs clear base vs non-type Nested
// ---------------------------------------------------------------------------

const DIRECT_BASE_HEADER: &str = "#pragma once\n\
namespace legacy {\n\
struct Ref { int v; };\n\
struct ShadowTypeBase { struct acme {}; struct Ref {}; };\n\
struct ShadowVarBase { int acme = 0; };\n\
struct ClearBase { int b = 0; };\n\
struct ShadowedUser : ShadowTypeBase {\n\
  ::legacy::Ref get() const { return ::legacy::Ref{1}; }\n\
};\n\
struct NonTypeUser : ShadowVarBase {\n\
  Ref get() const { return Ref{acme + 1}; }\n\
};\n\
struct ClearUser : ClearBase {\n\
  Ref get() const { return Ref{b + 1}; }\n\
};\n\
}\n";

const DIRECT_BASE_EDITED_OK: &str = "\
namespace acme {
struct Ref { int v; };
struct ShadowTypeBase { struct acme {}; struct Ref {}; };
struct ShadowVarBase { int acme = 0; };
struct ClearBase { int b = 0; };
}
namespace legacy {
struct ShadowedUser : acme::ShadowTypeBase {
  ::acme::Ref get() const { return ::acme::Ref{1}; }
};
struct NonTypeUser : acme::ShadowVarBase {
  acme::Ref get() const { return acme::Ref{acme + 1}; }
};
struct ClearUser : acme::ClearBase {
  acme::Ref get() const { return acme::Ref{b + 1}; }
};
}
int main() {
  return (legacy::ShadowedUser{}.get().v == 1
       && legacy::NonTypeUser{}.get().v == 1
       && legacy::ClearUser{}.get().v == 1) ? 0 : 1;
}
";

const DIRECT_BASE_EDITED_BAD: &str = "\
namespace acme {
struct Ref { int v; };
struct ShadowTypeBase { struct acme {}; };
}
namespace legacy {
struct ShadowedUser : acme::ShadowTypeBase {
  acme::Ref get() const { return acme::Ref{1}; }
};
}
int main() { return 0; }
";

#[test]
fn base_member_shadows_and_non_type_nested_does_not() {
    let sources = Sources::new(DIRECT_BASE_HEADER, EMPTY_MAIN);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let hdr = header_base(fe, "lookup.h", "legacy");
            let session = split_at(fe, hdr, DIRECT_BASE_HEADER, "lookup.h", "struct ShadowedUser");
            let acme = syms(fe, &["acme"]);

            let shadowed_ref = row_in(
                fe,
                hdr,
                DIRECT_BASE_HEADER,
                "::legacy::Ref{1}",
                "::legacy::".len(),
                RefRole::Type,
            );
            assert_eq!(
                respell_admissible_projected(&session, shadowed_ref, 1, false),
                Err(R::NoEvidence),
                "{compat}: base `struct acme` must block unrooted `acme::Ref`"
            );
            assert_eq!(
                respell_admissible_projected(&session, shadowed_ref, 1, true),
                Ok(acme.clone()),
                "{compat}: rooted `::acme::Ref` bypasses base shadow"
            );

            let plain = NamespaceLookupAt::new(fe.ast, fe.sm, &NsCounterfactual::NONE).unwrap();
            let shadowed_user = find_decl(fe, DeclKind::CXXRecord, "ShadowedUser");
            let at_shadowed = loc_in(hdr, DIRECT_BASE_HEADER, "return ::legacy::Ref{1};", 0);
            let ref_name = DeclName::ident(fe.ast.symbols().intern("Ref"));
            assert_eq!(
                plain.lookup(
                    at_shadowed,
                    shadowed_user,
                    &[],
                    false,
                    ref_name,
                    LookupKind::Ordinary
                ),
                Err(NsViewError::Unanswerable(shadowed_user)),
                "{compat}: base member `Ref` must block unqualified `Ref`"
            );

            let non_type_ret = row_in(
                fe,
                hdr,
                DIRECT_BASE_HEADER,
                "Ref get() const { return Ref{acme + 1}; }",
                0,
                RefRole::Type,
            );
            assert_eq!(
                respell_admissible_projected(&session, non_type_ret, 0, false),
                Ok(acme.clone()),
                "{compat}: non-type `int acme` does not shadow `acme::Ref`"
            );

            let clear_ret = row_in(
                fe,
                hdr,
                DIRECT_BASE_HEADER,
                "Ref get() const { return Ref{b + 1}; }",
                0,
                RefRole::Type,
            );
            assert_eq!(
                respell_admissible_projected(&session, clear_ret, 0, false),
                Ok(acme.clone()),
                "{compat}: clear base certifies unrooted"
            );
        });
        clang(&sources, compat, DIRECT_BASE_EDITED_OK, None);
        clang(&sources, compat, DIRECT_BASE_EDITED_BAD, Some("error"));
    }
}

// ---------------------------------------------------------------------------
// Two-level inheritance and using-declaration in a base
// ---------------------------------------------------------------------------

const TWO_LEVEL_HEADER: &str = "#pragma once\n\
namespace legacy {\n\
struct Ref { int v; };\n\
struct GrandClear { int g = 3; };\n\
struct MidClear : GrandClear {};\n\
struct GrandShadow { struct acme {}; struct Ref {}; };\n\
struct MidShadow : GrandShadow {};\n\
struct Origin { struct acme {}; struct Ref {}; };\n\
struct BaseUsing : private Origin { using Origin::acme; using Origin::Ref; };\n\
struct BaseAlias { using acme = int; };\n\
struct UserClear2 : MidClear {\n\
  Ref get() const { return Ref{g}; }\n\
};\n\
struct UserShadow2 : MidShadow {\n\
  ::legacy::Ref get() const { return ::legacy::Ref{4}; }\n\
};\n\
struct UserUsing : BaseUsing {\n\
  ::legacy::Ref get() const { return ::legacy::Ref{5}; }\n\
};\n\
struct UserAlias : BaseAlias {\n\
  ::legacy::Ref get() const { return ::legacy::Ref{6}; }\n\
};\n\
}\n";

const TWO_LEVEL_EDITED_OK: &str = "\
namespace acme {
struct Ref { int v; };
struct GrandClear { int g = 3; };
struct MidClear : GrandClear {};
struct GrandShadow { struct acme {}; struct Ref {}; };
struct MidShadow : GrandShadow {};
struct Origin { struct acme {}; struct Ref {}; };
struct BaseUsing : private Origin { using Origin::acme; using Origin::Ref; };
struct BaseAlias { using acme = int; };
}
namespace legacy {
struct UserClear2 : acme::MidClear {
  acme::Ref get() const { return acme::Ref{g}; }
};
struct UserShadow2 : acme::MidShadow {
  ::acme::Ref get() const { return ::acme::Ref{4}; }
};
struct UserUsing : acme::BaseUsing {
  ::acme::Ref get() const { return ::acme::Ref{5}; }
};
struct UserAlias : acme::BaseAlias {
  ::acme::Ref get() const { return ::acme::Ref{6}; }
};
}
int main() {
  return (legacy::UserClear2{}.get().v == 3
       && legacy::UserShadow2{}.get().v == 4
       && legacy::UserUsing{}.get().v == 5
       && legacy::UserAlias{}.get().v == 6) ? 0 : 1;
}
";

const TWO_LEVEL_USING_BAD: &str = "\
namespace acme {
struct Ref { int v; };
struct Origin { struct acme {}; };
struct BaseUsing : private Origin { using Origin::acme; };
}
namespace legacy {
struct UserUsing : acme::BaseUsing {
  acme::Ref get() const { return acme::Ref{5}; }
};
}
int main() { return 0; }
";

#[test]
fn inherited_two_levels_and_using_declaration_in_base() {
    let sources = Sources::new(TWO_LEVEL_HEADER, EMPTY_MAIN);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let hdr = header_base(fe, "lookup.h", "legacy");
            let session = split_at(fe, hdr, TWO_LEVEL_HEADER, "lookup.h", "struct UserClear2");
            let acme = syms(fe, &["acme"]);
            let plain = NamespaceLookupAt::new(fe.ast, fe.sm, &NsCounterfactual::NONE).unwrap();
            let ref_name = DeclName::ident(fe.ast.symbols().intern("Ref"));

            let clear2_ret = row_in(
                fe,
                hdr,
                TWO_LEVEL_HEADER,
                "Ref get() const { return Ref{g}; }",
                0,
                RefRole::Type,
            );
            assert_eq!(
                respell_admissible_projected(&session, clear2_ret, 0, false),
                Ok(acme.clone()),
                "{compat}: two-level clear base certifies"
            );

            for (label, needle, rec_name, check_unqual_ref) in [
                ("two-level shadow", "::legacy::Ref{4}", "UserShadow2", true),
                ("using-decl in base", "::legacy::Ref{5}", "UserUsing", true),
                ("type alias in base", "::legacy::Ref{6}", "UserAlias", false),
            ] {
                let id =
                    row_in(fe, hdr, TWO_LEVEL_HEADER, needle, "::legacy::".len(), RefRole::Type);
                assert_eq!(
                    respell_admissible_projected(&session, id, 1, false),
                    Err(R::NoEvidence),
                    "{compat}, {label}: unrooted must refuse"
                );
                assert_eq!(
                    respell_admissible_projected(&session, id, 1, true),
                    Ok(acme.clone()),
                    "{compat}, {label}: rooted must certify"
                );
                if check_unqual_ref {
                    let rec = find_decl(fe, DeclKind::CXXRecord, rec_name);
                    let at = loc_in(hdr, TWO_LEVEL_HEADER, needle, 0);
                    assert_eq!(
                        plain.lookup(at, rec, &[], false, ref_name, LookupKind::Ordinary),
                        Err(NsViewError::Unanswerable(rec)),
                        "{compat}, {label}: unqualified `Ref` must refuse"
                    );
                }
            }
        });
        clang(&sources, compat, TWO_LEVEL_EDITED_OK, None);
        clang(&sources, compat, TWO_LEVEL_USING_BAD, Some("error"));
    }
}

// ---------------------------------------------------------------------------
// Private bases and private members still shadow
// ---------------------------------------------------------------------------

const PRIVATE_BASE_HEADER: &str = "#pragma once\n\
namespace legacy {\n\
struct Ref { int v; };\n\
struct PubBase { struct acme {}; struct Ref {}; };\n\
struct PrivMemberBase { private: struct acme {}; struct Ref {}; };\n\
class DefaultPrivMid : PubBase {};\n\
struct UserPrivBase : private PubBase {\n\
  ::legacy::Ref get() const { return ::legacy::Ref{1}; }\n\
};\n\
struct UserPrivMem : PrivMemberBase {\n\
  ::legacy::Ref get() const { return ::legacy::Ref{2}; }\n\
};\n\
struct UserDefaultPriv : DefaultPrivMid {\n\
  ::legacy::Ref get() const { return ::legacy::Ref{3}; }\n\
};\n\
}\n";

const PRIVATE_BASE_EDITED_OK: &str = "\
namespace acme {
struct Ref { int v; };
struct PubBase { struct acme {}; struct Ref {}; };
struct PrivMemberBase { private: struct acme {}; struct Ref {}; };
class DefaultPrivMid : PubBase {};
}
namespace legacy {
struct UserPrivBase : private acme::PubBase {
  ::acme::Ref get() const { return ::acme::Ref{1}; }
};
struct UserPrivMem : acme::PrivMemberBase {
  ::acme::Ref get() const { return ::acme::Ref{2}; }
};
struct UserDefaultPriv : acme::DefaultPrivMid {
  ::acme::Ref get() const { return ::acme::Ref{3}; }
};
}
int main() {
  return (legacy::UserPrivBase{}.get().v == 1
       && legacy::UserPrivMem{}.get().v == 2
       && legacy::UserDefaultPriv{}.get().v == 3) ? 0 : 1;
}
";

const PRIVATE_BASE_EDITED_BAD: &str = "\
namespace acme {
struct Ref { int v; };
struct PubBase { struct acme {}; };
}
namespace legacy {
struct UserPrivBase : private acme::PubBase {
  acme::Ref get() const { return acme::Ref{1}; }
};
}
int main() { return 0; }
";

#[test]
fn private_base_and_private_member_still_shadow() {
    let sources = Sources::new(PRIVATE_BASE_HEADER, EMPTY_MAIN);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let hdr = header_base(fe, "lookup.h", "legacy");
            let session = split_at(fe, hdr, PRIVATE_BASE_HEADER, "lookup.h", "struct UserPrivBase");
            let acme = syms(fe, &["acme"]);
            let plain = NamespaceLookupAt::new(fe.ast, fe.sm, &NsCounterfactual::NONE).unwrap();
            let ref_name = DeclName::ident(fe.ast.symbols().intern("Ref"));

            for (label, needle, rec_name) in [
                ("private base", "::legacy::Ref{1}", "UserPrivBase"),
                ("private member in base", "::legacy::Ref{2}", "UserPrivMem"),
                ("class default-private base", "::legacy::Ref{3}", "UserDefaultPriv"),
            ] {
                let id =
                    row_in(fe, hdr, PRIVATE_BASE_HEADER, needle, "::legacy::".len(), RefRole::Type);
                assert_eq!(
                    respell_admissible_projected(&session, id, 1, false),
                    Err(R::NoEvidence),
                    "{compat}, {label}: private member/base must still shadow unrooted"
                );
                assert_eq!(
                    respell_admissible_projected(&session, id, 1, true),
                    Ok(acme.clone()),
                    "{compat}, {label}: rooted must certify"
                );
                let rec = find_decl(fe, DeclKind::CXXRecord, rec_name);
                let at = loc_in(hdr, PRIVATE_BASE_HEADER, needle, 0);
                assert_eq!(
                    plain.lookup(at, rec, &[], false, ref_name, LookupKind::Ordinary),
                    Err(NsViewError::Unanswerable(rec)),
                    "{compat}, {label}: unqualified `Ref` must still be shadowed"
                );
            }
        });
        clang(&sources, compat, PRIVATE_BASE_EDITED_OK, None);
        clang(&sources, compat, PRIVATE_BASE_EDITED_BAD, Some("error"));
    }
}

// ---------------------------------------------------------------------------
// Dependent and incomplete bases refuse; concrete template bases certify
// ---------------------------------------------------------------------------

const DEPENDENT_BASE_HEADER: &str = "#pragma once\n\
namespace legacy {\n\
struct Ref { int v; };\n\
struct ClearBase { int b = 0; };\n\
template<class T> struct DepBase { int d = 0; };\n\
template<class T> struct DepParam : T {\n\
  Ref get() const { return Ref{1}; }\n\
};\n\
template<class T> struct DepSpec : DepBase<T> {\n\
  Ref get() const { return Ref{2}; }\n\
};\n\
template<class... Bs> struct DepPack : Bs... {\n\
  Ref get() const { return Ref{3}; }\n\
};\n\
template<class T> struct DepOuter {\n\
  struct InnerBase { int b = 0; };\n\
  struct DepCtxDerived : InnerBase {\n\
    Ref get() const { return Ref{4}; }\n\
  };\n\
};\n\
template<class T> struct ConcreteBaseTemplate : ClearBase {\n\
  Ref get() const { return Ref{b + 5}; }\n\
};\n\
struct ConcreteSpecDerived : DepBase<int> {\n\
  Ref get() const { return Ref{d + 6}; }\n\
};\n\
}\n";

const DEPENDENT_BASE_EDITED_OK: &str = "\
namespace acme {
struct Ref { int v; };
struct ClearBase { int b = 0; };
template<class T> struct DepBase { int d = 0; };
}
namespace legacy {
template<class T> struct ConcreteBaseTemplate : acme::ClearBase {
  acme::Ref get() const { return acme::Ref{b + 5}; }
};
struct ConcreteSpecDerived : acme::DepBase<int> {
  acme::Ref get() const { return acme::Ref{d + 6}; }
};
}
int main() {
  return (legacy::ConcreteBaseTemplate<int>{}.get().v == 5
       && legacy::ConcreteSpecDerived{}.get().v == 6) ? 0 : 1;
}
";

#[test]
fn dependent_bases_refuse_simulated_lookup_while_recorded_route_certifies_rooted() {
    let sources = Sources::new(DEPENDENT_BASE_HEADER, EMPTY_MAIN);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let hdr = header_base(fe, "lookup.h", "legacy");
            let session = split_at(
                fe,
                hdr,
                DEPENDENT_BASE_HEADER,
                "lookup.h",
                "template<class T> struct DepParam",
            );
            let acme = syms(fe, &["acme"]);

            for (label, needle) in [
                ("template parameter base", "Ref get() const { return Ref{1}; }"),
                ("dependent template-id base", "Ref get() const { return Ref{2}; }"),
                ("pack expansion base", "Ref get() const { return Ref{3}; }"),
                ("dependent-context member base", "Ref get() const { return Ref{4}; }"),
            ] {
                let id = row_in(fe, hdr, DEPENDENT_BASE_HEADER, needle, 0, RefRole::Type);
                assert_eq!(
                    respell_admissible_projected(&session, id, 0, false),
                    Err(R::NoEvidence),
                    "{compat}, {label}: dependent base must refuse unrooted simulated lookup"
                );
                assert_eq!(
                    respell_admissible_projected(&session, id, 0, true),
                    Ok(acme.clone()),
                    "{compat}, {label}: recorded Complete route certifies rooted spelling"
                );
            }

            for (label, needle) in [
                ("template with concrete base", "Ref get() const { return Ref{b + 5}; }"),
                ("derived from concrete specialization", "Ref get() const { return Ref{d + 6}; }"),
            ] {
                let id = row_in(fe, hdr, DEPENDENT_BASE_HEADER, needle, 0, RefRole::Type);
                assert_eq!(
                    respell_admissible_projected(&session, id, 0, false),
                    Ok(acme.clone()),
                    "{compat}, {label}: concrete complete base must certify"
                );
            }
        });
        clang(&sources, compat, DEPENDENT_BASE_EDITED_OK, None);
    }
}

#[test]
fn incomplete_base_refuses_under_error_recovery() {
    const INC_SRC: &str = "\
namespace legacy {
struct Ref { int v; };
struct Incomplete;
struct BadDerived : Incomplete {
  Ref get() const { return Ref{0}; }
};
}
";
    for compat in ["19", "22"] {
        let inc_sources = Sources::new("", INC_SRC);
        let path = inc_sources.0.join("main.cpp");
        let args = [
            "-std=c++20".to_owned(),
            "-fsyntax-only".to_owned(),
            format!("-fclang-compat={compat}"),
            path.to_string_lossy().into_owned(),
        ];
        let mut opts = FrontEndOptions::default();
        opts.written_refs = true;
        opts.decl_extents = true;
        opts.pp_record = true;
        let rep = run_front_end("kiln++", &args, opts, |fe| {
            let plain = NamespaceLookupAt::new(fe.ast, fe.sm, &NsCounterfactual::NONE).unwrap();
            let bad = find_decl(fe, DeclKind::CXXRecord, "BadDerived");
            let main_base = fe.sm.loc(fe.main_file.unwrap(), 0);
            let at = loc_in(main_base, INC_SRC, "Ref get()", 0);
            let ref_name = DeclName::ident(fe.ast.symbols().intern("Ref"));
            assert_eq!(
                plain.lookup(at, bad, &[], false, ref_name, LookupKind::Ordinary),
                Err(NsViewError::Unanswerable(bad)),
                "{compat}: incomplete base must refuse"
            );
        })
        .unwrap();
        assert!(rep.errors > 0, "{compat}: incomplete base is ill-formed C++");
        assert!(rep.value.is_some());
    }
}

// ---------------------------------------------------------------------------
// Injected-class-names: same entity, different entity, access, ambiguity,
// qualifier shadow, and base-clause before `{`
// ---------------------------------------------------------------------------

const INJECTED_HEADER: &str = "#pragma once\n\
namespace other {\n\
struct Base { int o = 9; };\n\
struct acme { int a = 7; };\n\
}\n\
namespace n1 { struct DupBase {}; }\n\
namespace n2 { struct DupBase {}; }\n\
namespace legacy {\n\
struct Ref { int v; };\n\
struct Base { int b = 1; };\n\
struct MidPriv : private Base {};\n\
class MidClassPriv : Base {};\n\
struct MidProt : protected Base {};\n\
struct UserSame : Base {\n\
  void m() {}\n\
};\n\
struct UserDirectPriv : private Base {\n\
  void m() {}\n\
};\n\
struct UserProt : MidProt {\n\
  void m() {}\n\
};\n\
struct UserInaccPriv : MidPriv {\n\
  void m() {}\n\
};\n\
struct UserInaccClass : MidClassPriv {\n\
  void m() {}\n\
};\n\
struct UserDifferent : other::Base {\n\
  void m() {}\n\
};\n\
struct UserAmbig : n1::DupBase, n2::DupBase {\n\
  void m() {}\n\
};\n\
struct UserAcmeBase : other::acme {\n\
  Ref get() const { return Ref{a}; }\n\
};\n\
struct UserBodyShadow : Base {\n\
  struct Base { int inner = 2; };\n\
};\n\
}\n";

const INJECTED_EDITED_OK: &str = "\
#include <type_traits>
namespace other {
struct Base { int o = 9; };
struct acme { int a = 7; };
}
namespace acme {
struct Ref { int v; };
struct Base { int b = 1; };
struct MidProt : protected Base {};
}
namespace legacy {
struct UserSame : acme::Base {
  Base copy() const { return *this; }
};
struct UserDirectPriv : private acme::Base {
  Base copy() const { return *this; }
};
struct UserProt : acme::MidProt {
  Base copy() const { return *this; }
};
struct UserAcmeBase : other::acme {
  ::acme::Ref get() const { return ::acme::Ref{a}; }
};
struct UserBodyShadow : acme::Base {
  struct Base { int inner = 2; };
};
}
static_assert(std::is_same_v<decltype(legacy::UserSame{}.copy()), acme::Base>);
static_assert(std::is_same_v<decltype(legacy::UserDirectPriv{}.copy()), acme::Base>);
static_assert(std::is_same_v<decltype(legacy::UserProt{}.copy()), acme::Base>);
static_assert(std::is_base_of_v<acme::Base, legacy::UserBodyShadow>);
int main() {
  return (legacy::UserSame{}.copy().b == 1
       && legacy::UserAcmeBase{}.get().v == 7) ? 0 : 1;
}
";

const INJECTED_INACC_BAD: &str = "\
namespace acme {
struct Base { int b = 1; };
struct MidPriv : private Base {};
}
namespace legacy {
struct UserInaccPriv : acme::MidPriv {
  Base copy() const { return Base{}; }
};
}
int main() { return 0; }
";

const INJECTED_ACME_SHADOW_BAD: &str = "\
namespace other { struct acme { int a = 7; }; }
namespace acme { struct Ref { int v; }; }
namespace legacy {
struct UserAcmeBase : other::acme {
  acme::Ref get() const { return acme::Ref{a}; }
};
}
int main() { return 0; }
";

#[test]
fn injected_class_name_accessible_same_and_different_entity() {
    let sources = Sources::new(INJECTED_HEADER, EMPTY_MAIN);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let hdr = header_base(fe, "lookup.h", "legacy");
            let op = opening(fe, "lookup.h", "legacy");
            let plain = NamespaceLookupAt::new(fe.ast, fe.sm, &NsCounterfactual::NONE).unwrap();
            let split_lookup =
                split_lookup_at(fe, hdr, INJECTED_HEADER, "lookup.h", "struct UserSame : Base");

            let base_name = DeclName::ident(fe.ast.symbols().intern("Base"));
            let legacy_ns = fe.ast.primary_context(op);
            let legacy_base = fe.ast.first(
                fe.ast
                    .lookup_ns_qualified(legacy_ns, base_name, LookupKind::Ordinary)
                    .single()
                    .unwrap(),
            );
            let other_ns = find_decl(fe, DeclKind::Namespace, "other");
            let other_base = fe.ast.first(
                fe.ast
                    .lookup_ns_qualified(other_ns, base_name, LookupKind::Ordinary)
                    .single()
                    .unwrap(),
            );

            for (label, rec_name, marker) in [
                ("public base", "UserSame", "struct UserSame : Base {\nvoid m()"),
                (
                    "direct private base",
                    "UserDirectPriv",
                    "struct UserDirectPriv : private Base {\nvoid m()",
                ),
                ("indirect protected base", "UserProt", "struct UserProt : MidProt {\nvoid m()"),
            ] {
                let rec = find_decl(fe, DeclKind::CXXRecord, rec_name);
                let at = loc_in(hdr, INJECTED_HEADER, marker, marker.len());
                for (view_label, lk) in [("plain", &plain), ("split", &split_lookup)] {
                    let res = lk
                        .lookup(at, rec, &[], false, base_name, LookupKind::Ordinary)
                        .unwrap_or_else(|e| panic!("{compat}, {label}, {view_label}: {e:?}"))
                        .expect("found");
                    assert_eq!(res.namespace, None);
                    assert_eq!(
                        res.found.single().map(|d| fe.ast.first(d)),
                        Some(legacy_base),
                        "{compat}, {label}, {view_label}"
                    );
                }
            }

            let user_diff = find_decl(fe, DeclKind::CXXRecord, "UserDifferent");
            let diff_marker = "struct UserDifferent : other::Base {\nvoid m()";
            let at_diff = loc_in(hdr, INJECTED_HEADER, diff_marker, diff_marker.len());
            let diff_res = plain
                .lookup(at_diff, user_diff, &[], false, base_name, LookupKind::Ordinary)
                .unwrap()
                .unwrap();
            assert_eq!(diff_res.found.single().map(|d| fe.ast.first(d)), Some(other_base));
            assert_ne!(other_base, legacy_base);
        });
        clang(&sources, compat, INJECTED_EDITED_OK, None);
    }
}

#[test]
fn injected_class_name_inaccessible_ambiguous_qualifier_and_base_clause() {
    let sources = Sources::new(INJECTED_HEADER, EMPTY_MAIN);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let hdr = header_base(fe, "lookup.h", "legacy");
            let session = split_at(fe, hdr, INJECTED_HEADER, "lookup.h", "struct UserSame : Base");
            let acme = syms(fe, &["acme"]);
            let plain = NamespaceLookupAt::new(fe.ast, fe.sm, &NsCounterfactual::NONE).unwrap();
            let base_name = DeclName::ident(fe.ast.symbols().intern("Base"));

            for (label, rec_name, marker) in [
                (
                    "indirect explicit private",
                    "UserInaccPriv",
                    "struct UserInaccPriv : MidPriv {\nvoid m()",
                ),
                (
                    "indirect class default private",
                    "UserInaccClass",
                    "struct UserInaccClass : MidClassPriv {\nvoid m()",
                ),
            ] {
                let rec = find_decl(fe, DeclKind::CXXRecord, rec_name);
                let at = loc_in(hdr, INJECTED_HEADER, marker, marker.len());
                assert_eq!(
                    plain.lookup(at, rec, &[], false, base_name, LookupKind::Ordinary),
                    Err(NsViewError::Unanswerable(rec)),
                    "{compat}, {label}: inaccessible injected-class-name must refuse"
                );
            }

            let dup_name = DeclName::ident(fe.ast.symbols().intern("DupBase"));
            let user_ambig = find_decl(fe, DeclKind::CXXRecord, "UserAmbig");
            let ambig_marker = "struct UserAmbig : n1::DupBase, n2::DupBase {\nvoid m()";
            let at_ambig = loc_in(hdr, INJECTED_HEADER, ambig_marker, ambig_marker.len());
            assert_eq!(
                plain.lookup(at_ambig, user_ambig, &[], false, dup_name, LookupKind::Ordinary),
                Err(NsViewError::Unanswerable(user_ambig)),
                "{compat}: ambiguous injected-class-name must refuse"
            );

            let acme_base_ref = row_in(
                fe,
                hdr,
                INJECTED_HEADER,
                "Ref get() const { return Ref{a}; }",
                0,
                RefRole::Type,
            );
            assert_eq!(
                respell_admissible_projected(&session, acme_base_ref, 0, false),
                Err(R::NoEvidence),
                "{compat}: base injected-class-name `acme` must shadow unrooted `acme::Ref`"
            );
            assert_eq!(
                respell_admissible_projected(&session, acme_base_ref, 0, true),
                Ok(acme.clone()),
                "{compat}: rooted `::acme::Ref` escapes base injected-class-name `acme`"
            );

            let body_shadow_base =
                row_in(fe, hdr, INJECTED_HEADER, "struct UserBodyShadow : Base", 24, RefRole::Base);
            assert_eq!(
                respell_admissible_projected(&session, body_shadow_base, 0, false),
                Ok(acme.clone()),
                "{compat}: body member does not shadow base-specifier before `{{`"
            );
        });
        clang(&sources, compat, INJECTED_INACC_BAD, Some("private"));
        clang(&sources, compat, INJECTED_ACME_SHADOW_BAD, Some("error"));
    }
}

// ---------------------------------------------------------------------------
// Virtual diamonds and repeated non-virtual bases
// ---------------------------------------------------------------------------

const DIAMOND_HEADER: &str = "#pragma once\n\
namespace legacy {\n\
struct Ref { int v; };\n\
struct VClear { int v = 10; };\n\
struct VLeftClear : virtual VClear {};\n\
struct VRightClear : virtual VClear {};\n\
struct VShadow { struct acme {}; struct Ref {}; };\n\
struct VLeftShadow : virtual VShadow {};\n\
struct VRightShadow : virtual VShadow {};\n\
struct VDomBase { int x = 1; };\n\
struct VDomLeft : virtual VDomBase { struct acme {}; };\n\
struct VDomRight : virtual VDomBase {};\n\
struct RBaseClear { int r = 20; };\n\
struct RLeftClear : RBaseClear {};\n\
struct RRightClear : RBaseClear {};\n\
struct RBaseAmbig { int Ref = 0; };\n\
struct RLeftAmbig : RBaseAmbig {};\n\
struct RRightAmbig : RBaseAmbig {};\n\
struct RLeftType { struct acme {}; };\n\
struct RRightType { struct acme {}; };\n\
struct DiamondClear : VLeftClear, VRightClear {\n\
  Ref get() const { return Ref{v}; }\n\
};\n\
struct DiamondShadow : VLeftShadow, VRightShadow {\n\
  ::legacy::Ref get() const { return ::legacy::Ref{11}; }\n\
};\n\
struct DiamondDom : VDomLeft, VDomRight {\n\
  ::legacy::Ref get() const { return ::legacy::Ref{12}; }\n\
};\n\
struct RepeatedClear : RLeftClear, RRightClear {\n\
  Ref get() const { return Ref{RLeftClear::r}; }\n\
};\n\
struct RepeatedSubobjAmbig : RLeftAmbig, RRightAmbig {\n\
  void m() {}\n\
};\n\
struct RepeatedTypeAmbig : RLeftType, RRightType {\n\
  ::legacy::Ref get() const { return ::legacy::Ref{13}; }\n\
};\n\
}\n";

const DIAMOND_EDITED_OK: &str = "\
namespace acme {
struct Ref { int v; };
struct VClear { int v = 10; };
struct VLeftClear : virtual VClear {};
struct VRightClear : virtual VClear {};
struct VShadow { struct acme {}; struct Ref {}; };
struct VLeftShadow : virtual VShadow {};
struct VRightShadow : virtual VShadow {};
struct VDomBase { int x = 1; };
struct VDomLeft : virtual VDomBase { struct acme {}; };
struct VDomRight : virtual VDomBase {};
struct RBaseClear { int r = 20; };
struct RLeftClear : RBaseClear {};
struct RRightClear : RBaseClear {};
struct RLeftType { struct acme {}; };
struct RRightType { struct acme {}; };
}
namespace legacy {
struct DiamondClear : acme::VLeftClear, acme::VRightClear {
  acme::Ref get() const { return acme::Ref{v}; }
};
struct DiamondShadow : acme::VLeftShadow, acme::VRightShadow {
  ::acme::Ref get() const { return ::acme::Ref{11}; }
};
struct DiamondDom : acme::VDomLeft, acme::VDomRight {
  ::acme::Ref get() const { return ::acme::Ref{12}; }
};
struct RepeatedClear : acme::RLeftClear, acme::RRightClear {
  acme::Ref get() const { return acme::Ref{acme::RLeftClear::r}; }
};
struct RepeatedTypeAmbig : acme::RLeftType, acme::RRightType {
  ::acme::Ref get() const { return ::acme::Ref{13}; }
};
}
int main() {
  return (legacy::DiamondClear{}.get().v == 10
       && legacy::DiamondShadow{}.get().v == 11
       && legacy::DiamondDom{}.get().v == 12
       && legacy::RepeatedClear{}.get().v == 20
       && legacy::RepeatedTypeAmbig{}.get().v == 13) ? 0 : 1;
}
";

const DIAMOND_SHADOW_BAD: &str = "\
namespace acme {
struct Ref { int v; };
struct VShadow { struct acme {}; };
struct VLeftShadow : virtual VShadow {};
struct VRightShadow : virtual VShadow {};
}
namespace legacy {
struct DiamondShadow : acme::VLeftShadow, acme::VRightShadow {
  acme::Ref get() const { return acme::Ref{11}; }
};
}
int main() { return 0; }
";

const REPEATED_AMBIG_BAD: &str = "\
namespace acme {
struct Ref { int v; };
struct RLeftType { struct acme {}; };
struct RRightType { struct acme {}; };
}
namespace legacy {
struct RepeatedTypeAmbig : acme::RLeftType, acme::RRightType {
  acme::Ref get() const { return acme::Ref{13}; }
};
}
int main() { return 0; }
";

#[test]
fn virtual_diamond_and_repeated_non_virtual_bases() {
    let sources = Sources::new(DIAMOND_HEADER, EMPTY_MAIN);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let hdr = header_base(fe, "lookup.h", "legacy");
            let session = split_at(fe, hdr, DIAMOND_HEADER, "lookup.h", "struct DiamondClear");
            let acme = syms(fe, &["acme"]);
            let plain = NamespaceLookupAt::new(fe.ast, fe.sm, &NsCounterfactual::NONE).unwrap();
            let ref_name = DeclName::ident(fe.ast.symbols().intern("Ref"));

            for (label, needle) in [
                ("virtual diamond clear", "Ref get() const { return Ref{v}; }"),
                ("repeated non-virtual clear", "Ref get() const { return Ref{RLeftClear::r}; }"),
            ] {
                let id = row_in(fe, hdr, DIAMOND_HEADER, needle, 0, RefRole::Type);
                assert_eq!(
                    respell_admissible_projected(&session, id, 0, false),
                    Ok(acme.clone()),
                    "{compat}, {label}: unrooted must certify"
                );
            }

            for (label, needle) in [
                ("virtual diamond shadowed", "::legacy::Ref{11}"),
                ("virtual diamond dominated", "::legacy::Ref{12}"),
                ("repeated distinct types", "::legacy::Ref{13}"),
            ] {
                let id = row_in(fe, hdr, DIAMOND_HEADER, needle, "::legacy::".len(), RefRole::Type);
                assert_eq!(
                    respell_admissible_projected(&session, id, 1, false),
                    Err(R::NoEvidence),
                    "{compat}, {label}: unrooted must refuse"
                );
                assert_eq!(
                    respell_admissible_projected(&session, id, 1, true),
                    Ok(acme.clone()),
                    "{compat}, {label}: rooted must certify"
                );
            }

            let ambig = find_decl(fe, DeclKind::CXXRecord, "RepeatedSubobjAmbig");
            let ambig_marker = "struct RepeatedSubobjAmbig : RLeftAmbig, RRightAmbig {\nvoid m()";
            let at_ambig = loc_in(hdr, DIAMOND_HEADER, ambig_marker, ambig_marker.len());
            assert_eq!(
                plain.lookup(at_ambig, ambig, &[], false, ref_name, LookupKind::Ordinary),
                Err(NsViewError::Unanswerable(ambig)),
                "{compat}: ambiguous non-static base member must refuse"
            );

            let d_shadow = find_decl(fe, DeclKind::CXXRecord, "DiamondShadow");
            let at_d_shadow = loc_in(hdr, DIAMOND_HEADER, "::legacy::Ref{11}", 0);
            assert_eq!(
                plain.lookup(at_d_shadow, d_shadow, &[], false, ref_name, LookupKind::Ordinary),
                Err(NsViewError::Unanswerable(d_shadow)),
                "{compat}: virtual diamond member `Ref` must refuse"
            );
        });
        clang(&sources, compat, DIAMOND_EDITED_OK, None);
        clang(&sources, compat, DIAMOND_SHADOW_BAD, Some("error"));
        clang(&sources, compat, REPEATED_AMBIG_BAD, Some("ambiguous"));
    }
}

// ---------------------------------------------------------------------------
// Out-of-line decl-specifiers and template-heads before declarator-id are
// OUTSIDE class scope and must fail closed instead of resolving via
// injected-class-name ([basic.lookup.unqual], [class.mfct],
// [class.static.data]).
// ---------------------------------------------------------------------------

const OOL_CF_MAIN: &str = "\
struct Base { int b = 0; };
namespace other { struct Base { int o = 0; }; }
namespace legacy {
struct User : ::Base { Base f() const; };
Base User::f() const { return {}; }
}
int main() { return legacy::User{}.f().b; }
";

const OOL_CF_EDITED_BAD: &str = "\
struct Base { int b = 0; };
namespace legacy {
struct Base { int o = 0; };
struct User : ::Base { Base f() const; };
Base User::f() const { return {}; }
}
int main() { return legacy::User{}.f().b; }
";

#[test]
fn out_of_line_return_type_counterfactual_refuses_injected() {
    let sources = Sources::new("", OOL_CF_MAIN);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let main_base = fe.sm.loc(fe.main_file.unwrap(), 0);
            let legacy_ns = fe.ast.primary_context(find_decl(fe, DeclKind::Namespace, "legacy"));
            let other_ns = fe.ast.primary_context(find_decl(fe, DeclKind::Namespace, "other"));
            let base_name = DeclName::ident(fe.ast.symbols().intern("Base"));
            let other_base = fe
                .ast
                .lookup_ns_qualified(other_ns, base_name, LookupKind::Ordinary)
                .single()
                .unwrap();
            let user = find_decl(fe, DeclKind::CXXRecord, "User");
            let ool_f = find_ool_decl(fe, DeclKind::CXXMethod, "f");
            let at_ret = loc_in(main_base, OOL_CF_MAIN, "Base User::f() const", 0);

            let add = [(NsRef::Real(legacy_ns), other_base)];
            let remove = [(NsRef::Real(other_ns), other_base)];
            let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
            let cf_lookup = NamespaceLookupAt::new(fe.ast, fe.sm, &cf).unwrap();
            let plain = NamespaceLookupAt::new(fe.ast, fe.sm, &NsCounterfactual::NONE).unwrap();

            for (label, lk) in [("counterfactual", &cf_lookup), ("plain", &plain)] {
                assert_eq!(
                    lk.lookup(at_ret, ool_f, &[], false, base_name, LookupKind::Ordinary),
                    Err(NsViewError::Unanswerable(user)),
                    "{compat}, {label}: leading `Base` before `User::f` is outside class scope"
                );
            }
        });
        clang(&sources, compat, OOL_CF_EDITED_BAD, Some("return type"));
    }
}

const OOL_SPLIT_HEADER: &str = "#pragma once\n\
namespace legacy {\n\
struct Base { int b = 0; };\n\
struct User : Base {\n\
  static Base s;\n\
  Base f() const;\n\
  void g(Base);\n\
  auto h() -> Base;\n\
};\n\
Base User::s = Base{};\n\
Base User::f() const { return {}; }\n\
void User::g(Base) {}\n\
auto User::h() -> Base { return {}; }\n\
}\n";

const OOL_SPLIT_EDITED_OK: &str = "\
namespace acme {
struct Base { int b = 0; };
}
namespace legacy {
struct User : acme::Base {
  static Base s;
  Base f() const;
  void g(Base);
  auto h() -> Base;
};
acme::Base User::s = Base{};
acme::Base User::f() const { return {}; }
void User::g(Base) {}
auto User::h() -> Base { return {}; }
}
int main() {
  legacy::User u;
  u.g(legacy::User::s);
  return u.f().b + u.h().b;
}
";

const OOL_SPLIT_UNQUAL_RET_BAD: &str = "\
namespace acme { struct Base { int b = 0; }; }
namespace legacy {
struct User : acme::Base { Base f() const; };
Base User::f() const { return {}; }
}
int main() { return 0; }
";

const OOL_SPLIT_UNQUAL_STATIC_BAD: &str = "\
namespace acme { struct Base { int b = 0; }; }
namespace legacy {
struct User : acme::Base { static Base s; };
Base User::s = Base{};
}
int main() { return 0; }
";

#[test]
fn out_of_line_split_before_vs_after_declarator_id() {
    let sources = Sources::new(OOL_SPLIT_HEADER, EMPTY_MAIN);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let hdr = header_base(fe, "lookup.h", "legacy");
            let plain = NamespaceLookupAt::new(fe.ast, fe.sm, &NsCounterfactual::NONE).unwrap();
            let split =
                split_lookup_at(fe, hdr, OOL_SPLIT_HEADER, "lookup.h", "struct User : Base");
            let base_name = DeclName::ident(fe.ast.symbols().intern("Base"));
            let base = fe.ast.first(find_decl(fe, DeclKind::CXXRecord, "Base"));
            let user = find_decl(fe, DeclKind::CXXRecord, "User");
            let ool_s = find_ool_decl(fe, DeclKind::Var, "s");
            let ool_f = find_ool_decl(fe, DeclKind::CXXMethod, "f");
            let ool_g = find_ool_decl(fe, DeclKind::CXXMethod, "g");
            let ool_h = find_ool_decl(fe, DeclKind::CXXMethod, "h");

            let at_ret = loc_in(hdr, OOL_SPLIT_HEADER, "Base User::f() const", 0);
            let at_static_ty = loc_in(hdr, OOL_SPLIT_HEADER, "Base User::s = Base{};", 0);
            let at_static_init = loc_in(hdr, OOL_SPLIT_HEADER, "= Base{};", 2);
            let at_param = loc_in(hdr, OOL_SPLIT_HEADER, "void User::g(Base)", 13);
            let at_trailing = loc_in(hdr, OOL_SPLIT_HEADER, "auto User::h() -> Base", 18);

            for (view_label, lk) in [("plain", &plain), ("split", &split)] {
                for (label, at, encl) in [
                    ("out-of-line return type", at_ret, ool_f),
                    ("out-of-line static member type", at_static_ty, ool_s),
                ] {
                    assert_eq!(
                        lk.lookup(at, encl, &[], false, base_name, LookupKind::Ordinary),
                        Err(NsViewError::Unanswerable(user)),
                        "{compat}, {view_label}, {label} must refuse"
                    );
                }
                for (label, at, encl) in [
                    ("out-of-line parameter", at_param, ool_g),
                    ("out-of-line trailing return", at_trailing, ool_h),
                    ("out-of-line static initializer", at_static_init, ool_s),
                ] {
                    let res = lk
                        .lookup(at, encl, &[], false, base_name, LookupKind::Ordinary)
                        .unwrap_or_else(|e| panic!("{compat}, {view_label}, {label}: {e:?}"))
                        .expect("found");
                    assert_eq!(
                        res.found.single().map(|d| fe.ast.first(d)),
                        Some(base),
                        "{compat}, {view_label}, {label} must resolve to injected Base"
                    );
                }
            }
        });
        clang(&sources, compat, OOL_SPLIT_EDITED_OK, None);
        clang(&sources, compat, OOL_SPLIT_UNQUAL_RET_BAD, Some("error"));
        clang(&sources, compat, OOL_SPLIT_UNQUAL_STATIC_BAD, Some("error"));
    }
}

const OOL_TMPL_AND_NESTED_HEADER: &str = "#pragma once\n\
namespace legacy {\n\
struct Base { int b = 0; };\n\
struct User : Base {\n\
  template<class T> void tmpl();\n\
  template<Base* P> void nttp();\n\
};\n\
template<class T = Base> void User::tmpl() {}\n\
template<Base* P> void User::nttp() {}\n\
template<class T> struct TUser : Base {\n\
  Base f() const;\n\
};\n\
template<class T> Base TUser<T>::f() const { return {}; }\n\
struct Outer : Base {\n\
  struct Inner { Base f() const; };\n\
};\n\
Base Outer::Inner::f() const { return {}; }\n\
}\n";

#[test]
fn out_of_line_template_head_and_nested_class_before_declarator_id() {
    let sources = Sources::new(OOL_TMPL_AND_NESTED_HEADER, EMPTY_MAIN);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let hdr = header_base(fe, "lookup.h", "legacy");
            let plain = NamespaceLookupAt::new(fe.ast, fe.sm, &NsCounterfactual::NONE).unwrap();
            let base_name = DeclName::ident(fe.ast.symbols().intern("Base"));
            let base = fe.ast.first(find_decl(fe, DeclKind::CXXRecord, "Base"));
            let user = find_decl(fe, DeclKind::CXXRecord, "User");
            let outer = find_decl(fe, DeclKind::CXXRecord, "Outer");
            let tuser = find_decl(fe, DeclKind::CXXRecord, "TUser");

            let ool_tmpl = find_ool_decl(fe, DeclKind::CXXMethod, "tmpl");
            let ool_nttp = find_ool_decl(fe, DeclKind::CXXMethod, "nttp");
            let at_tmpl = loc_in(hdr, OOL_TMPL_AND_NESTED_HEADER, "class T = Base>", 10);
            let at_nttp =
                loc_in(hdr, OOL_TMPL_AND_NESTED_HEADER, "template<Base* P> void User::nttp()", 9);
            assert_eq!(
                plain.lookup(at_tmpl, ool_tmpl, &[], false, base_name, LookupKind::Ordinary),
                Err(NsViewError::Unanswerable(user)),
                "{compat}: default template argument before `User::tmpl` must refuse"
            );
            assert_eq!(
                plain.lookup(at_nttp, ool_nttp, &[], false, base_name, LookupKind::Ordinary),
                Err(NsViewError::Unanswerable(user)),
                "{compat}: non-type template parameter before `User::nttp` must refuse"
            );

            let f_name = DeclName::ident(fe.ast.symbols().intern("f"));
            let ool_tf = fe
                .ast
                .decls
                .ids()
                .find(|&d| {
                    let r = fe.ast.decls.get(d);
                    r.kind() == DeclKind::CXXMethod
                        && r.name() == f_name
                        && r.ctx().map(|c| fe.ast.first(c)) == Some(fe.ast.first(tuser))
                        && fe.ast.decl_extents.rows_of(d).any(|e| e.qual.is_valid())
                })
                .unwrap();
            let at_tf =
                loc_in(hdr, OOL_TMPL_AND_NESTED_HEADER, "template<class T> Base TUser<T>::f()", 18);
            assert_eq!(
                plain.lookup(at_tf, ool_tf, &[], false, base_name, LookupKind::Ordinary),
                Err(NsViewError::Unanswerable(tuser)),
                "{compat}: leading `Base` before `TUser<T>::f` must refuse"
            );

            let inner = find_decl(fe, DeclKind::CXXRecord, "Inner");
            let ool_inner_f = fe
                .ast
                .decls
                .ids()
                .find(|&d| {
                    let r = fe.ast.decls.get(d);
                    r.kind() == DeclKind::CXXMethod
                        && r.name() == f_name
                        && r.ctx().map(|c| fe.ast.first(c)) == Some(fe.ast.first(inner))
                        && fe.ast.decl_extents.rows_of(d).any(|e| e.qual.is_valid())
                })
                .unwrap();
            let at_inner_ret =
                loc_in(hdr, OOL_TMPL_AND_NESTED_HEADER, "Base Outer::Inner::f() const", 0);
            let at_inner_body = loc_in(
                hdr,
                OOL_TMPL_AND_NESTED_HEADER,
                "Base Outer::Inner::f() const { return {}; }",
                31,
            );
            assert_eq!(
                plain.lookup(
                    at_inner_ret,
                    ool_inner_f,
                    &[],
                    false,
                    base_name,
                    LookupKind::Ordinary
                ),
                Err(NsViewError::Unanswerable(outer)),
                "{compat}: leading `Base` before `Outer::Inner::f` is outside `Outer` scope"
            );
            let body_res = plain
                .lookup(at_inner_body, ool_inner_f, &[], false, base_name, LookupKind::Ordinary)
                .unwrap()
                .unwrap();
            assert_eq!(
                body_res.found.single().map(|d| fe.ast.first(d)),
                Some(base),
                "{compat}: body of `Outer::Inner::f` is inside `Outer` scope"
            );
        });
    }
}

const OOL_OWN_NAME_MAIN: &str = "\
namespace legacy {
namespace inner {
struct User {
  int v = 0;
  User make() const;
};
User User::make() const { User r; return r; }
}
struct Outer {
  struct Nested {
    int v = 0;
    Nested make() const;
  };
};
Outer::Nested Outer::Nested::make() const { Nested r; return r; }
}
int main() {
  return legacy::inner::User{}.make().v + legacy::Outer::Nested{}.make().v;
}
";

const OOL_OWN_NAME_BAD: &str = "\
namespace legacy {
struct Outer {
  struct Nested {
    int v = 0;
    Nested make() const;
  };
};
Nested Outer::Nested::make() const { Nested r; return r; }
}
int main() { return 0; }
";

#[test]
fn out_of_line_own_class_name_before_declarator_id_refuses() {
    let sources = Sources::new("", OOL_OWN_NAME_MAIN);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let main_base = fe.sm.loc(fe.main_file.unwrap(), 0);
            let plain = NamespaceLookupAt::new(fe.ast, fe.sm, &NsCounterfactual::NONE).unwrap();

            let user = find_decl(fe, DeclKind::CXXRecord, "User");
            let user_name = DeclName::ident(fe.ast.symbols().intern("User"));
            let make_name = DeclName::ident(fe.ast.symbols().intern("make"));
            let ool_user_make = fe
                .ast
                .decls
                .ids()
                .find(|&d| {
                    let r = fe.ast.decls.get(d);
                    r.kind() == DeclKind::CXXMethod
                        && r.name() == make_name
                        && r.ctx().map(|c| fe.ast.first(c)) == Some(fe.ast.first(user))
                        && fe.ast.decl_extents.rows_of(d).any(|e| e.qual.is_valid())
                })
                .unwrap();
            let at_user_ret = loc_in(main_base, OOL_OWN_NAME_MAIN, "User User::make() const", 0);
            let at_user_body = loc_in(main_base, OOL_OWN_NAME_MAIN, "User r; return r;", 0);
            assert_eq!(
                plain.lookup(
                    at_user_ret,
                    ool_user_make,
                    &[],
                    false,
                    user_name,
                    LookupKind::Ordinary
                ),
                Err(NsViewError::Unanswerable(user)),
                "{compat}: leading `User` before `User::make` must not resolve via class scope"
            );
            let user_body_res = plain
                .lookup(at_user_body, ool_user_make, &[], false, user_name, LookupKind::Ordinary)
                .unwrap()
                .unwrap();
            assert_eq!(
                user_body_res.found.single().map(|d| fe.ast.first(d)),
                Some(fe.ast.first(user))
            );

            let nested = find_decl(fe, DeclKind::CXXRecord, "Nested");
            let nested_name = DeclName::ident(fe.ast.symbols().intern("Nested"));
            let ool_nested_make = fe
                .ast
                .decls
                .ids()
                .find(|&d| {
                    let r = fe.ast.decls.get(d);
                    r.kind() == DeclKind::CXXMethod
                        && r.name() == make_name
                        && r.ctx().map(|c| fe.ast.first(c)) == Some(fe.ast.first(nested))
                        && fe.ast.decl_extents.rows_of(d).any(|e| e.qual.is_valid())
                })
                .unwrap();
            let at_nested_ret =
                loc_in(main_base, OOL_OWN_NAME_MAIN, "Outer::Nested Outer::Nested::make()", 0);
            let at_nested_body = loc_in(main_base, OOL_OWN_NAME_MAIN, "Nested r; return r;", 0);
            assert_eq!(
                plain.lookup(
                    at_nested_ret,
                    ool_nested_make,
                    &[],
                    false,
                    nested_name,
                    LookupKind::Ordinary,
                ),
                Err(NsViewError::Unanswerable(nested)),
                "{compat}: leading return type before `Outer::Nested::make` is outside class scope"
            );
            let nested_body_res = plain
                .lookup(
                    at_nested_body,
                    ool_nested_make,
                    &[],
                    false,
                    nested_name,
                    LookupKind::Ordinary,
                )
                .unwrap()
                .unwrap();
            assert_eq!(
                nested_body_res.found.single().map(|d| fe.ast.first(d)),
                Some(fe.ast.first(nested))
            );
        });
        clang(&sources, compat, OOL_OWN_NAME_MAIN, None);
        clang(&sources, compat, OOL_OWN_NAME_BAD, Some("unknown type name"));
    }
}

// ---------------------------------------------------------------------------
// WP-5497: member-access qualifier / destructor name on a type-dependent object
// ---------------------------------------------------------------------------

// Clang 19 & 22 observed execution on the silent-miscompile variant
// (`struct Other : legacy::Base, OB { typedef OB Base; };`):
// - original (`p->Base::m()`): compiles and exits 12 (`Other::Base` = `OB`, 1*10 + 2).
// - rooted (`p->::acme::Base::m()`): compiles and exits 11 (calls `acme::Base::m`, 1*10 + 1).
// On the error variant (`struct Other : OB { typedef OB Base; };`), original
// exits 12 while `p->::acme::Base::m()` fails to compile ("'acme::Base::m' is
// not a member of class 'Other'").
const DEP_MEMBER_QUAL_HEADER: &str = "#pragma once\n\
namespace legacy {\n\
struct Base { int m() { return 1; } };\n\
using Alias = Base;\n\
template<class U> struct TB { int k() { return 3; } };\n\
struct Der : Base, TB<int> {};\n\
template<class T> int call(T* p) { return p->Base::m(); }\n\
template<class T> int call_alias(T* p) { return p->Alias::m(); }\n\
template<class T> int call_tb(T& r) { return r.TB<int>::k(); }\n\
template<class T> int call_tb_kw(T* p) { return p->template TB<int>::k(); }\n\
template<class T> void call_dtor_unqual(T* p) { p->~Base(); }\n\
template<class T> void call_dtor_qual(T* p) { p->Base::~Base(); }\n\
template<class T> int call_rooted(T* p) { return p->::legacy::Base::m(); }\n\
namespace In { struct IBase { int m() { return 4; } }; }\n\
template<class U> using AT = TB<U>;\n\
struct Conc : Base, In::IBase, TB<int> {};\n\
template<class T> int call_nsq(T* p) { return p->In::IBase::m(); }\n\
template<class T> int call_tb_nsarg(T* p) { return p->TB<In::IBase>::k(); }\n\
template<class T> struct DB : T { int g() { return this->Base::m(); } };\n\
template<class T> struct NDB : Conc {\n\
  int zj() { return this->In::IBase::m(); }\n\
  int zt() { return this->AT<T>::k(); }\n\
};\n\
inline int call_concrete(Der* p) { return p->legacy::Base::m(); }\n\
}\n";

const DEP_MEMBER_QUAL_MAIN: &str = "#include \"lookup.h\"\n\
struct OB { int m() { return 2; } };\n\
struct OtherSilent : legacy::Base, OB {\n\
  typedef OB Base;\n\
  typedef OB Alias;\n\
};\n\
struct OtherErr : OB {\n\
  typedef OB Base;\n\
};\n\
int main() {\n\
  OtherSilent os;\n\
  OtherErr oe;\n\
  legacy::Der d;\n\
  legacy::Base b;\n\
  legacy::call_dtor_unqual(&b);\n\
  legacy::call_dtor_qual(&d);\n\
  return (legacy::call(&d) * 10 + legacy::call(&os) == 12\n\
       && legacy::call(&d) * 10 + legacy::call(&oe) == 12\n\
       && legacy::call_alias(&os) == 2\n\
       && legacy::call_tb(d) == 3\n\
       && legacy::call_tb_kw(&d) == 3\n\
       && legacy::call_concrete(&d) == 1) ? 0 : 1;\n\
}\n";

#[test]
fn dependent_member_access_qualifier_refuses_with_named_reason() {
    let sources = Sources::new(DEP_MEMBER_QUAL_HEADER, DEP_MEMBER_QUAL_MAIN);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let hdr = header_base(fe, "lookup.h", "legacy");
            let session = split_at(
                fe,
                hdr,
                DEP_MEMBER_QUAL_HEADER,
                "lookup.h",
                "template<class T> int call(",
            );
            let acme = syms(fe, &["acme"]);

            let base_nns = row_in(fe, hdr, DEP_MEMBER_QUAL_HEADER, "Base::m(); }", 0, RefRole::Nns);
            let alias_nns =
                row_in(fe, hdr, DEP_MEMBER_QUAL_HEADER, "Alias::m(); }", 0, RefRole::Nns);
            let tb_nns =
                row_in(fe, hdr, DEP_MEMBER_QUAL_HEADER, "TB<int>::k(); }", 0, RefRole::Nns);
            let tb_kw_nns = row_in(
                fe,
                hdr,
                DEP_MEMBER_QUAL_HEADER,
                "template TB<int>::k(); }",
                9,
                RefRole::Nns,
            );
            let dtor_unqual =
                row_in(fe, hdr, DEP_MEMBER_QUAL_HEADER, "p->~Base();", 4, RefRole::Type);
            let dtor_qual_first =
                row_in(fe, hdr, DEP_MEMBER_QUAL_HEADER, "p->Base::~Base();", 3, RefRole::Type);
            let nsq_in =
                row_in(fe, hdr, DEP_MEMBER_QUAL_HEADER, "p->In::IBase::m();", 3, RefRole::Nns);
            let nsq_ibase =
                row_in(fe, hdr, DEP_MEMBER_QUAL_HEADER, "p->In::IBase::m();", 7, RefRole::Nns);
            let tb_nsarg_tb =
                row_in(fe, hdr, DEP_MEMBER_QUAL_HEADER, "p->TB<In::IBase>::k();", 3, RefRole::Nns);
            let this_base =
                row_in(fe, hdr, DEP_MEMBER_QUAL_HEADER, "this->Base::m();", 6, RefRole::Nns);

            for (label, id) in [
                ("p->Base::m()", base_nns),
                ("p->Alias::m()", alias_nns),
                ("r.TB<int>::k()", tb_nns),
                ("p->template TB<int>::k()", tb_kw_nns),
                ("p->~Base()", dtor_unqual),
                ("p->Base::~Base()", dtor_qual_first),
                ("p->In::IBase::m() [In]", nsq_in),
                ("p->In::IBase::m() [IBase]", nsq_ibase),
                ("p->TB<In::IBase>::k() [TB]", tb_nsarg_tb),
                ("this->Base::m()", this_base),
            ] {
                assert_eq!(
                    fe.ast.written_refs.route_state(id),
                    kiln_ast::written_refs::RouteState::NotInScope,
                    "{compat}, {label}: must stay NotInScope"
                );
                assert_eq!(
                    session.projected_ref_owner(id),
                    Err(R::DependentMemberQualifier),
                    "{compat}, {label}: projected_ref_owner must refuse with DependentMemberQualifier"
                );
                assert_eq!(
                    respell_admissible_projected(&session, id, 0, true),
                    Err(R::DependentMemberQualifier),
                    "{compat}, {label} rooted must refuse with DependentMemberQualifier"
                );
                assert_eq!(
                    respell_admissible_projected(&session, id, 0, false),
                    Err(R::DependentMemberQualifier),
                    "{compat}, {label} unrooted must refuse with DependentMemberQualifier"
                );
            }

            check_dep_member_qual_controls(fe, hdr, &session, compat, &acme);
        });
    }
}

fn check_dep_member_qual_controls(
    fe: &FrontEnd<'_, '_>,
    hdr: Loc,
    session: &RequalSession<'_, '_>,
    compat: &str,
    acme: &[Symbol],
) {
    // Rooted dependent original `p->::legacy::Base::m()`: looked up
    // from global scope only, so it keeps its routes and stays
    // certifiable via in-place `respell_admissible` (WP-5523).
    let rooted_legacy =
        row_in(fe, hdr, DEP_MEMBER_QUAL_HEADER, "p->::legacy::Base::m();", 5, RefRole::Nns);
    let rooted_base =
        row_in(fe, hdr, DEP_MEMBER_QUAL_HEADER, "p->::legacy::Base::m();", 13, RefRole::Nns);
    assert_eq!(
        fe.ast.written_refs.route_state(rooted_legacy),
        kiln_ast::written_refs::RouteState::Complete,
        "{compat}, p->::legacy::Base::m() `legacy` must stay Complete"
    );
    assert_eq!(
        fe.ast.written_refs.route_state(rooted_base),
        kiln_ast::written_refs::RouteState::Complete,
        "{compat}, p->::legacy::Base::m() `Base` must stay Complete"
    );
    let in_place =
        RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
    assert_eq!(
        respell_admissible(&in_place, rooted_legacy, 0, NsRef::Real(fe.ast.tu), false),
        Ok(vec![]),
        "{compat}, rooted dependent original `p->::legacy::Base::m()` must stay Ok([])"
    );
    assert_eq!(
        respell_admissible_projected(session, rooted_legacy, 1, true),
        Ok(acme.to_vec()),
        "{compat}, rooted dependent `p->::legacy::Base::m()` must certify in split session"
    );

    // Control: non-dependent object qualifier (`p->legacy::Base::m()` on concrete `Der*`)
    // is unaffected and still certifies.
    let concrete_ns =
        row_in(fe, hdr, DEP_MEMBER_QUAL_HEADER, "p->legacy::Base::m();", 3, RefRole::Nns);
    assert_eq!(
        respell_admissible_projected(session, concrete_ns, 1, true),
        Ok(acme.to_vec()),
        "{compat}, concrete object qualifier rooted must still certify"
    );
    assert_eq!(
        respell_admissible_projected(session, concrete_ns, 1, false),
        Ok(acme.to_vec()),
        "{compat}, concrete object qualifier unrooted must still certify"
    );

    // Template-argument names inside `p->TB<In::IBase>::k()` keep Complete routes
    // and certify in requalification (only `TB` is member-qualified; WP-5523).
    let targ_in =
        row_in(fe, hdr, DEP_MEMBER_QUAL_HEADER, "p->TB<In::IBase>::k();", 6, RefRole::Nns);
    let targ_ibase =
        row_in(fe, hdr, DEP_MEMBER_QUAL_HEADER, "p->TB<In::IBase>::k();", 10, RefRole::Type);
    for (label, id) in [("TB<In::IBase> In", targ_in), ("TB<In::IBase> IBase", targ_ibase)] {
        assert_eq!(
            fe.ast.written_refs.route_state(id),
            kiln_ast::written_refs::RouteState::Complete,
            "{compat}, {label} must keep Complete route"
        );
        assert!(
            session.projected_ref_owner(id).is_ok(),
            "{compat}, {label} projected_ref_owner must stay Ok"
        );
    }

    // Current-instantiation `this->In::IBase::m()` without dependent bases (`NDB`)
    // keeps Complete routes and certifies in requalification; `this->AT<T>::k()`
    // also keeps Complete routes, while requalification refuses with
    // `DependentMemberQualifier` because the access itself stays dependent (WP-5523).
    let ndb_in = row_in(fe, hdr, DEP_MEMBER_QUAL_HEADER, "this->In::IBase::m();", 6, RefRole::Nns);
    let ndb_ibase =
        row_in(fe, hdr, DEP_MEMBER_QUAL_HEADER, "this->In::IBase::m();", 10, RefRole::Nns);
    for (label, id) in [("NDB this->In", ndb_in), ("NDB this->IBase", ndb_ibase)] {
        assert_eq!(
            fe.ast.written_refs.route_state(id),
            kiln_ast::written_refs::RouteState::Complete,
            "{compat}, {label} must keep Complete route"
        );
        assert!(
            session.projected_ref_owner(id).is_ok(),
            "{compat}, {label} projected_ref_owner must stay Ok"
        );
    }
    let ndb_at = row_in(fe, hdr, DEP_MEMBER_QUAL_HEADER, "this->AT<T>::k();", 6, RefRole::Nns);
    assert_eq!(
        fe.ast.written_refs.route_state(ndb_at),
        kiln_ast::written_refs::RouteState::Complete,
        "{compat}, NDB this->AT<T>::k() `AT` keeps Complete route"
    );
    assert_eq!(
        session.projected_ref_owner(ndb_at),
        Err(R::DependentMemberQualifier),
        "{compat}, NDB this->AT<T>::k() `AT` projected_ref_owner refuses"
    );
    assert_eq!(
        respell_admissible_projected(session, ndb_at, 0, true),
        Err(R::DependentMemberQualifier),
        "{compat}, NDB this->AT<T>::k() `AT` requal refuses"
    );
}

// ---------------------------------------------------------------------------
// WP-5764: definition-only routes prove nothing
// ---------------------------------------------------------------------------

const DEF_ONLY_HEADER: &str = "#pragma once\n\
namespace legacy {\n\
struct Base { int m() { return 1; } };\n\
namespace In { struct IB { int m() { return 1; } }; }\n\
using AL = Base;\n\
template<class T> struct H : T, Base, In::IB {\n\
  int al() { return this->AL::m(); }\n\
  int in() { return this->In::IB::m(); }\n\
};\n\
template<class T> int obj(T t) { return t.In::IB::m(); }\n\
template<class T> int local(T) { struct L : T, In::IB {} l; return l.In::IB::m(); }\n\
}\n";

/// `Hides` has members `AL` and `In`. Clang 19 and 22: `t.In::IB::m()` and
/// `l.In::IB::m()` call `OB::m`, while `this->` keeps what the definition
/// found.
const DEF_ONLY_MAIN: &str = "#include \"lookup.h\"\n\
struct OB { int m() { return 2; } };\n\
struct Hides : OB { typedef OB AL; struct In { typedef OB IB; }; };\n\
int main() {\n\
  legacy::H<Hides> h;\n\
  return h.al() + h.in() == 2 && legacy::obj(Hides()) == 2 && legacy::local(Hides()) == 2 ? 0 : 1;\n\
}\n";

/// The object's class can have the first name of the qualifier at
/// instantiation, so what the definition context finds need not be what the
/// specialization calls. The definition-only routes are there, no proven
/// route is, and every requalification answer is the one kiln gave before
/// the records existed (this table was taken from that kiln), except for the
/// object `l` of a local class with a dependent base: its class is searched
/// again too, so the answers are those for `t` (WP-5792).
#[test]
fn definition_only_routes_change_no_answer() {
    // The projected owner; the projected respelling, unrooted and rooted;
    // the respelling in place, unrooted and rooted.
    const THIS_AL: &str = "Ok(New(0)) Err(NoEvidence) Err(NoEvidence) Err(NoEvidence) \
                           Err(NoEvidence)";
    const THIS_IN: &str = "Ok(New(1)) Err(NoEvidence) Err(NoEvidence) Err(NoEvidence) \
                           Err(NoEvidence)";
    const OBJECT: &str = "Err(DependentMemberQualifier) Err(DependentMemberQualifier) \
                          Err(DependentMemberQualifier) Err(DependentMemberQualifier) \
                          Err(DependentMemberQualifier)";
    let sources = Sources::new(DEF_ONLY_HEADER, DEF_ONLY_MAIN);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let hdr = header_base(fe, "lookup.h", "legacy");
            let session =
                split_at(fe, hdr, DEF_ONLY_HEADER, "lookup.h", "template<class T> struct H");
            let in_place =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let (mut changed, mut states) = (Vec::new(), Vec::new());
            for (needle, plus, want) in [
                ("this->AL::m();", 6, THIS_AL),
                ("this->In::IB::m();", 6, THIS_IN),
                ("this->In::IB::m();", 10, THIS_IN),
                ("t.In::IB::m();", 2, OBJECT),
                ("t.In::IB::m();", 6, OBJECT),
                ("l.In::IB::m();", 2, OBJECT),
                ("l.In::IB::m();", 6, OBJECT),
            ] {
                let id = row_in(fe, hdr, DEF_ONLY_HEADER, needle, plus, RefRole::Nns);
                let what = format!("{compat}, {needle} +{plus}");
                let refs = &fe.ast.written_refs;
                let set = refs.def_only_routes(id).unwrap_or_else(|| panic!("{what}"));
                assert!(set.complete && set.routes.len() == 1, "{what}: {set:?}");
                let projected = |rooted| respell_admissible_projected(&session, id, 0, rooted);
                let tu = NsRef::Real(fe.ast.tu);
                let placed = |rooted| respell_admissible(&in_place, id, 0, tu, rooted);
                let got = format!(
                    "{:?} {:?} {:?} {:?} {:?}",
                    session.projected_ref_owner(id),
                    projected(false),
                    projected(true),
                    placed(false),
                    placed(true)
                );
                if got != want {
                    changed.push(format!("{what}: {got}"));
                }
                states.push((what, refs.route_state(id)));
            }
            // The answers first: they are what a reader that takes the
            // routes as proven changes.
            assert!(changed.is_empty(), "{changed:#?}");
            for (what, state) in states {
                assert_eq!(state, kiln_ast::written_refs::RouteState::NotInScope, "{what}");
            }
        });
        clang(&sources, compat, DEF_ONLY_MAIN, None);
    }
}

const TEMPLATE_FIRST_HEADER: &str = "#pragma once\n\
namespace legacy {\n\
struct Tg { char size[7]; };\n\
struct Kept {};\n\
}\n\
struct Tag { char size[3]; };\n\
template<class T> struct X { static int k() { return sizeof(T); } };\n\
template<class T> int obj(T *d) { return d->X<legacy::Tg>::k(); }\n\
template<class T> int type(T *d) { return d->X<decltype(legacy::Tg())>::k(); }\n\
template<class T> int local(T) {\n\
  struct L : T, X<legacy::Tg>, X<Tag> {} l; return l.X<legacy::Tg>::k(); }\n";

const TEMPLATE_FIRST_MAIN: &str = "#include \"lookup.h\"\n\
struct Empty {};\n\
struct D : X<legacy::Tg>, X<Tag> {};\n\
int main() { D d; return obj(&d) + type(&d) + local(Empty()) == 21 ? 0 : 1; }\n";

/// `d->X<legacy::Tg>::k()` where `X` has neither a route nor a definition-only
/// record: the names inside the argument list are looked up in the enclosing
/// context, keep their routes, and are respelled as before WP-5764 when
/// `legacy::Tg` moves to `acme`.
#[test]
fn template_argument_in_a_member_qualifier_is_respelled() {
    let sources = Sources::new(TEMPLATE_FIRST_HEADER, TEMPLATE_FIRST_MAIN);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let hdr = header_base(fe, "lookup.h", "legacy");
            let session = split_at(fe, hdr, TEMPLATE_FIRST_HEADER, "lookup.h", "struct Kept");
            let acme = syms(fe, &["acme"]);
            for (needle, first) in [
                ("d->X<legacy::Tg>", "d->X<"),
                ("d->X<decltype(legacy::Tg", "d->X<decltype("),
                ("l.X<legacy::Tg>", "l.X<"),
            ] {
                let row = |plus, role| {
                    row_in(fe, hdr, TEMPLATE_FIRST_HEADER, needle, first.len() + plus, role)
                };
                for id in [row(0, RefRole::Nns), row("legacy::".len(), RefRole::Type)] {
                    for (replaced, want) in [(0, Err(R::QualifierUnstable)), (1, Ok(acme.clone()))]
                    {
                        assert_eq!(
                            respell_admissible_projected(&session, id, replaced, false),
                            want,
                            "{compat}, {needle}, {replaced} replaced"
                        );
                    }
                }
            }
        });
        clang(&sources, compat, TEMPLATE_FIRST_MAIN, None);
        let edited = TEMPLATE_FIRST_HEADER
            .replace("namespace legacy {\nstruct Tg", "namespace acme {\nstruct Tg")
            .replace("struct Kept", "}\nnamespace legacy {\nstruct Kept")
            .replace("legacy::Tg", "acme::Tg");
        let main = TEMPLATE_FIRST_MAIN
            .replace("#include \"lookup.h\"\n", "")
            .replace("legacy::Tg", "acme::Tg");
        clang(&sources, compat, &(edited + &main), None);
    }
}

// ---------------------------------------------------------------------------
// WP-5661: a local class of a template that no specialization changes
// ---------------------------------------------------------------------------

const CLOSED_LOCAL_HEADER: &str = "#pragma once\n\
namespace legacy {\n\
struct Base { int m() { return 1; } };\n\
struct D : Base {};\n\
inline int concrete(D c) { return c.legacy::Base::m(); }\n\
template<class T> int local(T) { struct L : Base {} l; return l.legacy::Base::m(); }\n\
}\n";

/// `l.legacy::Base::m()` on an object of a local class that no
/// specialization changes is certified like the same words on a concrete
/// object, with the same answers.
#[test]
fn a_closed_local_class_is_answered_like_a_concrete_object() {
    const MAIN: &str = "#include \"lookup.h\"\n\
int main() { return legacy::concrete(legacy::D()) == 1 && legacy::local(0) == 1 ? 0 : 1; }\n";
    let sources = Sources::new(CLOSED_LOCAL_HEADER, MAIN);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let hdr = header_base(fe, "lookup.h", "legacy");
            let session = split_at(fe, hdr, CLOSED_LOCAL_HEADER, "lookup.h", "inline int");
            let acme = vec![fe.ast.symbols().intern("acme")];
            let answers = |needle| {
                let row = |plus| row_in(fe, hdr, CLOSED_LOCAL_HEADER, needle, plus, RefRole::Nns);
                let (first, second) = (row(2), row(10));
                (
                    [first, second].map(|id| session.projected_ref_owner(id)),
                    [true, false].map(|rooted| {
                        [first, second]
                            .map(|id| respell_admissible_projected(&session, id, 1, rooted))
                    }),
                )
            };
            let want = answers("c.legacy::Base::m();");
            assert_eq!(want.1[0][0], Ok(acme), "{compat}: the control is certified");
            assert_eq!(answers("l.legacy::Base::m();"), want, "{compat}");
        });
        clang(&sources, compat, MAIN, None);
    }
}
