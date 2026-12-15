//! Qualifier edits on members of a retained explicit class specialization.
//! The specialization and declarator follow [temp.expl.spec] and
//! [dcl.meaning]. The qualifier must preserve lookup under [basic.lookup.qual].

use kiln_driver::{
    AddedUsingDirective, MemberDeclaratorForm, OpeningWrapSegment, SplitSide, respell_admissible,
    respell_member_declarator_admissible, respell_member_declarator_in_place,
};
use kiln_source::Loc;

use super::member::clang;
use super::*;

use MemberDeclaratorForm::{ParenthesizedRooted, Unrooted};
use RequalReason as R;
use SplitSide::{Moved, Retained};

const MACRO_CUT_HEADER: &str = "\
#pragma once
namespace legacy { int moved(); }
#define OPEN namespace legacy { namespace detail {
#define CLOSE } }
OPEN
template <class T> struct Keep;
template <> struct Keep<float> { static constexpr const char *member = \"x\"; };
struct Lift { static int value() { return 2; } };
CLOSE
";

const MACRO_CUT_SOURCE: &str = "\
#include \"lookup.h\"
using namespace legacy;
using namespace legacy::detail;
constexpr const char *detail::Keep<float>::member;
using Lift = detail::Lift;
int legacy::moved() { return Lift::value() + (Keep<float>::member[0] == 'x'); }
int main() { return moved() - 3; }
";

fn at(fe: &FrontEnd<'_, '_>, source: &str, text: &str, advance: usize) -> Loc {
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(source.find(text).unwrap() + advance).unwrap())
}

fn terminal(fe: &FrontEnd<'_, '_>, source: &str, name: &str) -> WrittenRefId {
    let offset = source.find(name).unwrap() + name.rfind("::").unwrap() + 2;
    let at = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap());
    fe.ast
        .written_refs
        .iter()
        .find(|(_, row)| {
            matches!(row.role, RefRole::Redecl | RefRole::SpecTarget) && row.range.lo == at
        })
        .unwrap_or_else(|| panic!("missing declaration of {name}"))
        .0
}

fn cut(
    opening: DeclId,
    start: Option<Loc>,
    end: Option<Loc>,
    side: SplitSide,
) -> OpeningWrapSegment {
    OpeningWrapSegment { opening, start, end, side }
}

#[test]
#[allow(clippy::too_many_lines, reason = "Keeps the complete macro-cut and edit sequence together")]
fn split_retained_specialization_matches_the_downstream_macro_cut() {
    let sources = Sources::new(MACRO_CUT_HEADER, MACRO_CUT_SOURCE);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let intern = |s: &str| ast.symbols().intern(s);
            let legacy = intern("legacy");
            let detail = intern("detail");
            let acme = intern("acme");
            let roots: Vec<_> = ast
                .namespace_defs()
                .filter(|n| {
                    n.parent == ast.tu && ast.decls.get(n.decl).name().as_ident() == Some(legacy)
                })
                .collect();
            assert_eq!(roots.len(), 2);
            let moved = roots[0].decl;
            let mixed = roots[1].decl;
            let nested = ast.namespace_defs().find(|n| n.parent == mixed).unwrap().decl;
            let header_at = fe.sm.expansion_loc(roots[1].namespace_kw);
            let header_base = fe.sm.entry_bounds(header_at).unwrap().0;
            let split_at = header_base
                .with_offset(u32::try_from(MACRO_CUT_HEADER.find("struct Lift").unwrap()).unwrap());
            let segments = [
                cut(moved, None, None, Moved),
                cut(mixed, None, Some(split_at), Retained),
                cut(mixed, Some(split_at), None, Moved),
                cut(nested, None, Some(split_at), Retained),
                cut(nested, Some(split_at), None, Moved),
            ];
            let added = [
                AddedUsingDirective {
                    at: at(
                        fe,
                        MACRO_CUT_SOURCE,
                        "using namespace legacy;",
                        "using namespace legacy;".len(),
                    ),
                    written: &[acme],
                    rooted: true,
                    target: &[acme],
                    guard: false,
                    at_boundary: None,
                },
                AddedUsingDirective {
                    at: at(
                        fe,
                        MACRO_CUT_SOURCE,
                        "using namespace legacy::detail;",
                        "using namespace legacy::detail;".len(),
                    ),
                    written: &[acme, detail],
                    rooted: true,
                    target: &[acme, detail],
                    guard: false,
                    at_boundary: None,
                },
            ];
            let split = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[moved, mixed],
                &segments,
                acme,
                &added,
            )
            .unwrap();
            assert!(split.unplaced_members().is_empty());
            let member = terminal(fe, MACRO_CUT_SOURCE, "detail::Keep<float>::member");
            let owner = NsRef::Real(ast.primary_context(nested));
            let tu = NsRef::Real(ast.tu);
            let expected = [legacy, detail];
            assert_eq!(respell_admissible(&split, member, 1, owner, true), Ok(expected.to_vec()));
            assert_eq!(respell_admissible(&split, member, 0, tu, false), Err(R::QualifierUnstable));
            assert_eq!(
                respell_member_declarator_admissible(&split, member, 0, tu, Unrooted),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_admissible(&split, member, 0, NsRef::New(0), true),
                Err(R::QualifierUnstable)
            );
            let edit =
                respell_member_declarator_admissible(&split, member, 1, owner, ParenthesizedRooted)
                    .unwrap();
            assert_eq!(edit.namespace_prefix, expected);
            let offset = |loc| fe.sm.offset_of(loc).unwrap().1 as usize;
            assert_eq!(
                &MACRO_CUT_SOURCE[offset(edit.declarator_id.lo)..offset(edit.declarator_id.hi)],
                "detail::Keep<float>::member"
            );

            let reopen = split.split_reopen_chain(split_at).unwrap().render(ast.symbols());
            let edited_header = MACRO_CUT_HEADER
                .replace("namespace legacy { int moved(); }", "namespace acme { int moved(); }")
                .replace("struct Lift", &format!("{reopen}\nstruct Lift"));
            let edited = MACRO_CUT_SOURCE
                .replace(
                    "using namespace legacy;",
                    "using namespace legacy;\nusing namespace ::acme;",
                )
                .replace(
                    "using namespace legacy::detail;",
                    "using namespace legacy::detail;\nusing namespace ::acme::detail;",
                )
                .replace("using Lift = detail::Lift;", "using Lift = ::acme::detail::Lift;")
                .replace("int legacy::moved()", "int acme::moved()");
            let image = Sources::new(&edited_header, "");
            clang(&image, compat, &edited, Some("ambiguous"));
            let path = edit
                .namespace_prefix
                .iter()
                .map(|s| s.as_str(ast.symbols()))
                .collect::<Vec<_>>()
                .join("::");
            for id in [
                format!("::{path}::Keep<float>::member"),
                format!("(::{path}::Keep<float>::member)"),
            ] {
                clang(&image, compat, &edited.replace("detail::Keep<float>::member", &id), None);
            }
        });
    }
}

const MEMBERS: &str = "\
using Argument = float;
namespace legacy { namespace detail {
template<class> struct Keep;
template<> struct Keep<float> {
    static int count;
    static int f();
    static int via_typedef;
    static int via_alias;
    template<class> static int specialize();
    struct Nested { static int nested(); };
};
using AliasType = Keep<float>;
template<class T> using AliasTemplate = Keep<T>;
template<class> struct Other;
template<class T> struct Other<T*> { static int partial; static int dependent; };
template<class> struct Member { static int get(); template<class> static int twice(); };
} }
namespace legacy { namespace detail { int moved; } }
namespace competing { namespace detail {
template<class> struct Keep;
template<> struct Keep<float> { static int count; };
} }
using namespace legacy;
int detail::Keep<float>::count = 3;
int detail::Keep<Argument>::f() { return count + 4; }
int detail::Keep<float>::Nested::nested() { return count + 8; }
int detail::AliasType::via_typedef = 13;
int detail::AliasTemplate<float>::via_alias = 17;
template<> int detail::Other<int*>::partial = 19;
template<class T> int detail::Other<T*>::dependent = 23;
template<> int detail::Member<int>::get() { return 29; }
template<> template<> int detail::Member<int>::twice<float>() { return 31; }
template<> int detail::Keep<float>::specialize<int>() { return 37; }
int main() {
    return !(legacy::detail::Keep<float>::count == 3 && legacy::detail::Keep<float>::f() == 7
        && legacy::detail::Keep<float>::Nested::nested() == 11 && legacy::detail::Member<int>::get() == 29);
}
";

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "Checks the accepted and refused members in the same split"
)]
fn split_keeps_only_proved_explicit_class_member_qualifiers() {
    let sources = Sources::new("", MEMBERS);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let legacy = ast.symbols().intern("legacy");
            let detail = ast.symbols().intern("detail");
            let roots: Vec<_> = ast
                .namespace_defs()
                .filter(|n| {
                    n.parent == ast.tu && ast.decls.get(n.decl).name().as_ident() == Some(legacy)
                })
                .collect();
            assert_eq!(roots.len(), 2);
            let retained = ast.namespace_defs().find(|n| n.parent == roots[0].decl).unwrap().decl;
            let other = ast
                .namespace_defs()
                .find(|n| {
                    ast.decls.get(n.parent).name().as_ident()
                        == Some(ast.symbols().intern("competing"))
                })
                .unwrap()
                .decl;
            let target = NsRef::Real(ast.primary_context(retained));
            let added = AddedUsingDirective {
                at: at(fe, MEMBERS, "using namespace legacy;", "using namespace legacy;".len()),
                written: &[acme],
                rooted: true,
                target: &[acme],
                guard: false,
                at_boundary: None,
            };
            let split = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[roots[1].decl],
                acme,
                &[added],
            )
            .unwrap();
            let mut image = MEMBERS.replace(
                "namespace legacy { namespace detail { int moved; } }",
                "namespace acme { namespace detail { int moved; } }",
            );
            for name in [
                "detail::Keep<float>::count",
                "detail::Keep<Argument>::f",
                "detail::Keep<float>::Nested::nested",
                "detail::Member<int>::get",
            ] {
                let member = terminal(fe, MEMBERS, name);
                let edit = respell_member_declarator_admissible(
                    &split,
                    member,
                    1,
                    target,
                    ParenthesizedRooted,
                )
                .unwrap_or_else(|err| panic!("compat-{compat}: {name}: {err:?}"));
                assert_eq!(edit.namespace_prefix, [legacy, detail]);
                assert_eq!(
                    respell_admissible(
                        &split,
                        member,
                        1,
                        NsRef::Real(ast.primary_context(other)),
                        true
                    ),
                    Err(R::QualifierUnstable)
                );
                image = image.replacen(name, &format!("(::legacy::{name})"), 1);
            }
            for name in [
                "detail::AliasType::via_typedef",
                "detail::AliasTemplate<float>::via_alias",
                "detail::Other<int*>::partial",
                "detail::Other<T*>::dependent",
                "detail::Keep<float>::specialize",
            ] {
                let member = terminal(fe, MEMBERS, name);
                let refusal = respell_member_declarator_admissible(
                    &split,
                    member,
                    1,
                    target,
                    ParenthesizedRooted,
                );
                assert!(
                    matches!(refusal, Err(R::MemberSpecialization | R::DependentName)),
                    "compat-{compat}: {name}: {refusal:?}"
                );
            }
            // The double specialization of a member template belongs to the
            // implicit class specialization and keeps the old proof path.
            let double = terminal(fe, MEMBERS, "detail::Member<int>::twice");
            assert_eq!(
                respell_admissible(&split, double, 1, target, true),
                Ok(vec![legacy, detail])
            );
            let unchanged =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let count = terminal(fe, MEMBERS, "detail::Keep<float>::count");
            assert_eq!(
                respell_member_declarator_in_place(
                    &unchanged,
                    count,
                    &[roots[0].decl],
                    acme,
                    ParenthesizedRooted
                ),
                Err(R::MemberSpecialization)
            );
            // Other declarators are untouched in this image, so omit the
            // independent companion directive that makes their heads ambiguous.
            clang(&sources, compat, &image, None);
        });
    }
}

#[test]
fn explicit_specialization_rechecks_names_in_the_retained_template_arguments() {
    let source = "\
namespace legacy { namespace detail {
struct Value {};
template<class> struct Keep;
template<> struct Keep<Value> { static int member; };
} }
namespace legacy { namespace other { struct Value {}; } }
using namespace legacy;
using namespace legacy::detail;
int detail::Keep<Value>::member = 5;
int main() { return legacy::detail::Keep<legacy::detail::Value>::member - 5; }
";
    retained_argument_lookup(
        source,
        "using namespace legacy::detail;",
        "detail::Keep<Value>::member",
    );
}

#[test]
fn explicit_specialization_rechecks_names_in_the_specialization_definition() {
    let source = "\
namespace legacy { namespace detail {
template<class T> struct Keep { static int member; };
} namespace args { using Tag = int; } }
namespace legacy { namespace other { using Tag = float; } }
using namespace legacy;
using namespace legacy::args;
template<> struct detail::Keep<Tag> { static int member; };
int detail::Keep<int>::member = 5;
int main() { return legacy::detail::Keep<int>::member - 5; }
";
    retained_argument_lookup(source, "using namespace legacy::args;", "detail::Keep<int>::member");
}

fn retained_argument_lookup(source: &str, directive: &str, declarator: &str) {
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let other = ast.symbols().intern("other");
            let moved = ast.namespace_def(opening(fe, "main.cpp", "other")).unwrap().parent;
            let target = NsRef::Real(ast.primary_context(opening(fe, "main.cpp", "detail")));
            let added = AddedUsingDirective {
                at: at(fe, source, directive, directive.len()),
                written: &[acme, other],
                rooted: true,
                target: &[acme, other],
                guard: false,
                at_boundary: None,
            };
            let split = |added: &[AddedUsingDirective<'_>]| {
                RequalSession::with_retained_openings(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[moved],
                    acme,
                    added,
                )
                .unwrap()
            };
            let member = terminal(fe, source, declarator);
            assert!(respell_admissible(&split(&[]), member, 1, target, true).is_ok());
            assert_eq!(
                respell_admissible(&split(&[added]), member, 1, target, true),
                Err(R::QualifierUnstable)
            );
        });
        let edited = source
            .replace("namespace legacy { namespace other", "namespace acme { namespace other")
            .replace(&format!("int {declarator}"), &format!("int ::legacy::{declarator}"));
        clang(&sources, compat, &edited, None);
        clang(
            &sources,
            compat,
            &edited.replace(directive, &format!("{directive}\nusing namespace ::acme::other;")),
            Some("ambiguous"),
        );
    }
}

#[test]
fn retained_specialization_through_an_inline_namespace_and_using_directive() {
    let source = "\
namespace legacy { inline namespace v1 { template<class> struct Keep; } }
namespace legacy { namespace other { int moved; } }
using namespace legacy;
template<> struct v1::Keep<float> { static int f(); static int from_inline(); };
int v1::Keep<float>::f() { return 41; }
int legacy::Keep<float>::from_inline() { return 43; }
int main() { return legacy::Keep<float>::f() + legacy::Keep<float>::from_inline() - 84; }
";
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let legacy = ast.symbols().intern("legacy");
            let v1 = ast.symbols().intern("v1");
            let target = NsRef::Real(ast.primary_context(opening(fe, "main.cpp", "v1")));
            let moved = ast.namespace_def(opening(fe, "main.cpp", "other")).unwrap().parent;
            let added = AddedUsingDirective {
                at: at(fe, source, "using namespace legacy;", "using namespace legacy;".len()),
                written: &[acme],
                rooted: true,
                target: &[acme],
                guard: false,
                at_boundary: None,
            };
            let split = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[moved],
                acme,
                &[added],
            )
            .unwrap();
            for name in ["v1::Keep<float>::f", "legacy::Keep<float>::from_inline"] {
                let member = terminal(fe, source, name);
                assert_eq!(
                    respell_admissible(&split, member, 1, target, true),
                    Ok(vec![legacy, v1]),
                    "compat-{compat}: {name}"
                );
            }
        });
        let edited = source
            .replace("namespace legacy { namespace other", "namespace acme { namespace other")
            .replace("using namespace legacy;", "using namespace legacy;\nusing namespace ::acme;")
            .replacen("int v1::Keep<float>::f", "int ::legacy::v1::Keep<float>::f", 1)
            .replacen(
                "int legacy::Keep<float>::from_inline",
                "int ::legacy::v1::Keep<float>::from_inline",
                1,
            );
        clang(&sources, compat, &edited, None);
    }
}
