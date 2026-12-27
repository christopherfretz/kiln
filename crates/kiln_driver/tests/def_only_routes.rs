//! Definition-only routes: what the definition context finds for a
//! member-access qualifier that a specialization can look up again
//! (spec/ast.md §18.16.9, WP-5764).

#![forbid(unsafe_code)]

mod scratch;

use kiln_ast::decl::DeclKind;
use kiln_ast::written_refs::{
    DefOnlySite, QualLink, QualStep, RefRole, RouteKind, RouteState, WrittenRefId, WrittenRefs,
};
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use scratch::scratch;

const TARGET: &str = "--target=x86_64-unknown-linux-gnu";

/// Another target, and another signedness of `char`.
const TARGETS: [&[&str]; 3] =
    [&[TARGET], &["--target=aarch64-linux-gnu"], &[TARGET, "-funsigned-char"]];

/// Parses `src` at both compatibility levels, in C++17, 20 and 23, with and
/// without keys.
fn each_mode(label: &str, src: &str, errors: bool, check: impl Fn(&FrontEnd<'_, '_>, &str) + Sync) {
    each_mode_with(label, src, errors, &[TARGET], check);
}

/// [`each_mode`] with other options for the target.
fn each_mode_with(
    label: &str,
    src: &str,
    errors: bool,
    target: &[&str],
    check: impl Fn(&FrontEnd<'_, '_>, &str) + Sync,
) {
    let dir = scratch(label);
    let main = dir.join("t.cpp");
    std::fs::write(&main, src).unwrap();
    for level in ["19", "22"] {
        for std in ["17", "20", "23"] {
            for keys in [false, true] {
                let what = format!("{label}, {target:?}, level {level}, C++{std}, keys={keys}");
                let mut args = vec![
                    format!("-std=c++{std}"),
                    format!("-fclang-compat={level}"),
                    "-fsyntax-only".to_owned(),
                    main.to_str().unwrap().to_owned(),
                ];
                args.extend(target.iter().map(|&t| t.to_owned()));
                let mut opts = FrontEndOptions::default();
                opts.written_refs = true;
                opts.written_ref_keys = keys;
                let report = run_front_end("kiln++", &args, opts, |fe| check(fe, &what)).unwrap();
                assert_eq!(report.errors != 0, errors, "{what}: {:?}", report.first_error);
            }
        }
    }
}

fn name(ast: &Ast, d: DeclId) -> String {
    if d == ast.tu {
        return "::".to_owned();
    }
    let mut out = String::new();
    kiln_ast::types::TypeNames::write_decl_name(ast, d, true, &mut out);
    out
}

/// `<line> <component> <site> <dependent base>: <scope>[>step...]-><found>, ...` for every
/// definition-only entry, in entry order.
fn def_only(fe: &FrontEnd<'_, '_>) -> Vec<String> {
    let ast = fe.ast;
    ast.written_refs
        .def_only_entries()
        .map(|(id, set)| {
            let row = ast.written_refs.get(id);
            assert_not_proven(&ast.written_refs, id);
            let line = fe.sm.line_col(fe.sm.spelling_loc(row.range.lo)).unwrap().line;
            let text = fe.sm.span_text(row.range).unwrap();
            let mut routes: Vec<String> = Vec::new();
            for r in &set.routes {
                let mut s = name(ast, r.scope);
                for step in &r.steps {
                    let step = match *step {
                        QualStep::Udir(d) => {
                            format!(">udir {}", name(ast, ast.using_directive_scopes(d).unwrap().1))
                        }
                        QualStep::Inline(d) => format!(">inline {}", name(ast, d)),
                        QualStep::AnonRecord(_) => ">anon".to_owned(),
                    };
                    s += &step;
                }
                routes.push(s + "->" + &name(ast, r.found));
            }
            let what = match (set.complete, set.ambiguous) {
                (false, _) => "incomplete".to_owned(),
                (true, true) => format!("ambiguous {}", routes.join(", ")),
                (true, false) => routes.join(", "),
            };
            format!(
                "{line} {text} {} {}: {what}",
                set.site.name(),
                set.object_dependent_base.name()
            )
        })
        .collect()
}

/// Every accessor a reader of proven routes uses answers as if the entry
/// had none.
fn assert_not_proven(refs: &WrittenRefs, id: WrittenRefId) {
    assert_eq!(refs.route_state(id), RouteState::NotInScope);
    assert!(refs.route_set_id(id).is_none());
    assert!(refs.routes(id).is_empty());
    assert!(!refs.routes_complete(id));
}

#[track_caller]
fn expect(label: &str, src: &str, errors: bool, want: &[&str]) {
    each_mode(label, src, errors, |fe, what| assert_eq!(def_only(fe), want, "{what}"));
}

/// `this->` in a class template with a dependent base, and an object of a
/// local class of a function template.
///
/// A qualified name after `this->` in a class template is found at the
/// template's definition: no compiler tried (clang 22 and 19, g++ 13, 14 and
/// 16.1, kiln at levels 22 and 19; C++17, 20 and 23) lets a member of a
/// dependent base with the same name hide it. After `t.` or `l.` clang finds
/// the base's.
#[test]
fn plain_qualifiers() {
    expect(
        "def_only_this",
        "\
namespace legacy { struct B { int m() { return 4; } }; }
template <class T> struct A {};
template <class T> struct C : A<T>, legacy::B { int g() { return this->legacy::B::m(); } };
int main() { return C<int>{}.g(); }
",
        false,
        &["3 legacy dependent-base yes: ::->legacy", "3 B dependent-base yes: legacy->legacy::B"],
    );
    expect(
        "def_only_local",
        "\
namespace legacy { struct B { int m() { return 4; } }; }
template <class T> int g(T) { struct L : legacy::B {} l; return l.legacy::B::m(); }
int main() { return g(1); }
",
        false,
        &["2 legacy templated-class no: ::->legacy", "2 B templated-class no: legacy->legacy::B"],
    );
}

const FORMS: &str = "\
namespace legacy {
  struct B { int m() { return 4; } };
  inline namespace v1 { struct I { int m() { return 5; } }; }
  template <class T> struct Tm { int m() { return 6; } };
  namespace in { struct U { int m() { return 7; } }; }
  using namespace in;
}
namespace AL = legacy;
namespace outer { using namespace legacy; }
template <class T> struct A {};
template <class T> struct C : A<T>, legacy::B, legacy::I, legacy::Tm<int>, legacy::U {
  int alias() { return this->AL::B::m(); }
  int directive() { return this->outer::B::m(); }
  int inline_found() { return this->legacy::I::m(); }
  int inline_named() { return this->legacy::v1::I::m(); }
  int template_id() { return this->legacy::Tm<int>::m(); }
  int directive_later() { return this->legacy::U::m(); }
  int dot() { return (*this).legacy::B::m(); }
  int rooted() { return this->::legacy::B::m(); }
  int decltype_first() { return this->decltype(legacy::B())::m(); }
  struct N : A<T>, legacy::B { int n() { return this->legacy::B::m(); } };
  int nested() { N n; return n.legacy::B::m(); }
};
int main() {
  C<int> c;
  C<int>::N n;
  return c.alias() + c.directive() + c.inline_found() + c.inline_named() + c.template_id()
       + c.directive_later() + c.dot() + c.rooted() + c.decltype_first() + n.n() + c.nested();
}
";

/// Aliases, using-directives, inline namespaces, template-ids and nested
/// classes. A rooted qualifier and the names inside `decltype` keep proven
/// routes.
#[test]
fn wider_forms() {
    expect(
        "def_only_forms",
        FORMS,
        false,
        &[
            "12 AL dependent-base yes: ::->AL",
            "12 B dependent-base yes: legacy->legacy::B",
            "13 outer dependent-base yes: ::->outer",
            "13 B dependent-base yes: outer>udir legacy->legacy::B",
            "14 legacy dependent-base yes: ::->legacy",
            "14 I dependent-base yes: legacy>inline legacy::v1->legacy::I",
            "15 legacy dependent-base yes: ::->legacy",
            "15 v1 dependent-base yes: legacy->legacy::v1",
            "15 I dependent-base yes: legacy::v1->legacy::I",
            "16 legacy dependent-base yes: ::->legacy",
            "16 Tm dependent-base yes: legacy->legacy::Tm",
            "17 legacy dependent-base yes: ::->legacy",
            "17 U dependent-base yes: legacy>udir legacy::in->legacy::in::U",
            "18 legacy dependent-base yes: ::->legacy",
            "18 B dependent-base yes: legacy->legacy::B",
            "21 legacy dependent-base yes: ::->legacy",
            "21 B dependent-base yes: legacy->legacy::B",
            "22 legacy templated-class yes: ::->legacy",
            "22 B templated-class yes: legacy->legacy::B",
        ],
    );
}

/// A first component that names a type or a template: a record in a class
/// template with a dependent base, where WP-5523 removed a route. For an
/// object of dependent type or of a member or local class of a template, a
/// plain name has one (WP-6774; the instantiation looks it up again), and the
/// template of a template-id has none (the instantiation keeps it). An
/// injected-class-name never has one.
#[test]
fn type_names() {
    expect(
        "def_only_types",
        "\
namespace legacy {
struct Base { int m() { return 1; } };
using AL = Base;
template <class U> struct TB { int k() { return 2; } };
template <class U> using AT = TB<U>;
template <class T> struct H : T, Base, TB<int> {
  int alias() { return this->AL::m(); }
  int alias_template() { return this->AT<int>::k(); }
  int keyword() { return this->template AT<int>::k(); }
  int injected() { return this->Base::m() + this->TB<int>::k(); }
  int out();
  struct N : T, Base { int m2() { return this->AL::m(); } };
  int nested(N n) { return n.AL::m(); }
};
template <class T> int H<T>::out() { return this->AL::m(); }
template <class T> struct H<T *> : T, Base { int partial() { return this->AL::m(); } };
template <class T> struct TC : TB<T> { int k2() { return this->TB<T>::k() + this->AT<T>::k(); } };
template <class T> int object(T t) { return t.AL::m() + t.template AT<int>::k(); }
template <class T> int local(T) { struct L : T, Base {} l; return l.AL::m(); }
}
namespace user {
using legacy::AL;
using namespace legacy;
template <class T> struct S : T, Base { int s() { return this->AL::m() + this->AT<T>::k(); } };
}
int main() { return 0; }
",
        false,
        &[
            "7 AL dependent-base yes: legacy->legacy::AL",
            "8 AT dependent-base yes: legacy->legacy::AT",
            "9 AT dependent-base yes: legacy->legacy::AT",
            "12 AL dependent-base yes: legacy->legacy::AL",
            "13 AL templated-class yes: legacy->legacy::AL",
            "15 AL dependent-base yes: legacy->legacy::AL",
            "16 AL dependent-base yes: legacy->legacy::AL",
            "17 TB dependent-base yes: legacy->legacy::TB",
            "17 AT dependent-base yes: legacy->legacy::AT",
            "18 AL dependent-object unknown: legacy->legacy::AL",
            "19 AL templated-class yes: legacy->legacy::AL",
            "24 AL dependent-base yes: user->user::AL",
            "24 AT dependent-base yes: ::>udir legacy->legacy::AT",
        ],
    );
}

const TYPE_FIRST: &str = "\
namespace legacy {
struct Base { int m() { return 1; } };
using AL = Base;
template <class T> struct A : Base {};
template <class T> struct M { struct Z : Base {}; };
template <class T> struct Q {
  struct K : Base {};
  int arrow(K *k) { return k->AL::m(); }
  int dot(K k) { return k.AL::m(); }
  int spec(A<T> *k) { return k->AL::m(); }
  int member(typename M<T>::Z *k) { return k->AL::m(); }
};
template <class T> int object(T t, T *p) { return t.AL::m() + p->AL::m(); }
template <class T> int local(T t) { struct L : T {} l; return l.AL::m(); }
}
int main() { return 0; }
";

/// A type named first by a plain name, on each kind of object that is not
/// `this` (WP-6774), and an unrelated edit: the records name the same
/// declarations. With `AL` in the object's class at the definition there is
/// none ([`proven_and_class_names_have_none`]).
#[test]
fn type_first_names_of_other_objects() {
    let want = [
        "8 AL templated-class no: legacy->legacy::AL",
        "9 AL templated-class no: legacy->legacy::AL",
        "10 AL dependent-object unknown: legacy->legacy::AL",
        "11 AL dependent-object unknown: legacy->legacy::AL",
        "13 AL dependent-object unknown: legacy->legacy::AL",
        "13 AL dependent-object unknown: legacy->legacy::AL",
        "14 AL templated-class yes: legacy->legacy::AL",
    ];
    expect("def_only_type_first", TYPE_FIRST, false, &want);
    let edited = TYPE_FIRST.replace("{ return 1; } };", "{ return 1; } int unrelated; };");
    expect("def_only_type_first_edit", &edited, false, &want);
    let provided =
        TYPE_FIRST.replace("struct K : Base {};", "struct K : Base { using AL = Base; };");
    expect("def_only_type_first_own", &provided, false, &want[2..]);
}

/// As [`carried_like_the_text`] for a type named first.
#[test]
fn type_first_names_are_carried() {
    let body = TYPE_FIRST.split("int main()").next().unwrap();
    let use_of = "int use() { return legacy::Base{}.m(); }\n";
    carried("def_only_carried_type_first", body, use_of, 7);
}

/// The definition context's lookup finds nothing it can give the routes of
/// (`both::Only`): an incomplete record. It is ambiguous for a class name
/// before `::m` (`both::B::m`): no entry, so no record. The ambiguous names
/// that have an entry have a complete record
/// ([`ambiguous_records_have_every_route`]). Two routes to one entity are
/// not ambiguous.
#[test]
fn no_complete_record_without_one_answer() {
    const HEAD: &str = "\
namespace l1 { struct B { int m() { return 1; } }; }
namespace l2 { using l1::B; }
namespace l3 { struct B { int m() { return 3; } }; }
namespace same { using namespace l1; using namespace l2; }
namespace both { using namespace l1; using namespace l3; }
template <class T> struct A {};
";
    expect(
        "def_only_two_routes",
        &format!(
            "{HEAD}\
template <class T> struct C : A<T>, l1::B {{ int g() {{ return this->same::B::m(); }} }};
template <class T> int o(T t) {{ return t.both::Only::m(); }}
int main() {{ return C<int>{{}}.g(); }}
"
        ),
        false,
        &[
            "7 same dependent-base yes: ::->same",
            "7 B dependent-base yes: same>udir l2->l2::B, same>udir l1->l1::B",
            "8 both dependent-object unknown: ::->both",
            "8 Only dependent-object unknown: incomplete",
        ],
    );
    // An ambiguous class name before `::m` has no entry at all, unlike an
    // ambiguous class template or a class name before `::~B()`.
    expect(
        "def_only_ambiguous",
        &format!(
            "{HEAD}\
template <class T> struct C : A<T>, l1::B {{ int g() {{ return this->both::B::m(); }} }};
template <class T> int o(T t) {{ return t.both::B::m(); }}
int main() {{ return 0; }}
"
        ),
        true,
        &["7 both dependent-base yes: ::->both", "8 both dependent-object unknown: ::->both"],
    );
}

/// An ambiguous class template, and an ambiguous class name before `::~B()`,
/// have an entry and so a record: complete, marked ambiguous, with the routes
/// of both candidates, through two using-directives or two inline namespaces.
/// The program is ill-formed.
#[test]
fn ambiguous_records_have_every_route() {
    let src = "\
namespace l1 { template <class T> struct TT { int m(); }; struct B {}; }
namespace l3 { template <class T> struct TT { int m(); }; struct B {}; }
namespace both { using namespace l1; using namespace l3; }
template <class T> int f(T t) { return t.both::TT<int>::m(); }
template <class T> void g(T *t) { t->both::B::~B(); }
namespace inl { inline namespace v1 { template <class T> struct TT { int m(); }; struct B {}; } inline namespace v2 { template <class T> struct TT { int m(); }; struct B {}; } }
template <class T> int h(T t) { return t.inl::TT<int>::m(); }
template <class T> void i(T *t) { t->inl::B::~B(); }
";
    for target in TARGETS {
        each_mode_with("def_only_ambiguous_routes", src, true, target, |fe, what| {
            let refs = &fe.ast.written_refs;
            let mut seen = Vec::new();
            for (id, set) in refs.def_only_entries() {
                assert_not_proven(refs, id);
                assert!(set.complete, "{what}: {set:?}");
                let text = fe.sm.span_text(refs.get(id).range).unwrap();
                let found: Vec<_> = set.routes.iter().map(|r| name(fe.ast, r.found)).collect();
                seen.push(format!("{text} {} {}", set.ambiguous, found.join(" ")));
            }
            assert_eq!(
                seen,
                [
                    "both false both",
                    "TT true l1::TT l3::TT",
                    "both false both",
                    "B true l1::B l3::B",
                    "inl false inl",
                    "TT true inl::TT inl::TT",
                    "inl false inl",
                    "B true inl::B inl::B",
                ],
                "{what}"
            );
            assert_eq!(
                def_only(fe),
                [
                    "4 both dependent-object unknown: ::->both",
                    "4 TT dependent-object unknown: ambiguous both>udir l1->l1::TT, both>udir l3->l3::TT",
                    "5 both dependent-object unknown: ::->both",
                    "5 B dependent-object unknown: ambiguous both>udir l1->l1::B, both>udir l3->l3::B",
                    "7 inl dependent-object unknown: ::->inl",
                    "7 TT dependent-object unknown: ambiguous inl>inline inl::v1->inl::TT, inl>inline inl::v2->inl::TT",
                    "8 inl dependent-object unknown: ::->inl",
                    "8 B dependent-object unknown: ambiguous inl>inline inl::v1->inl::B, inl>inline inl::v2->inl::B",
                ],
                "{what}"
            );
        });
    }
}

/// A first component that lookup finds in a block: a namespace alias in each
/// site form, and a using-declaration of a type or a template that the
/// object's class does not find. The scope of the route is the function.
/// `u4` to `u6` have no record: the object's class finds `B` itself, and `X`
/// is declared in the block, not by a using-declaration.
const BLOCK: &str = "\
namespace P { struct B { int m() { return 1; } }; typedef B TD; using AL = B; struct W { int m() { return 3; } }; template <class T> struct TB { int m() { return 2; } }; template <class T> using AT = TB<T>; }
template <class T> struct A : P::TB<T>, P::W {};
template <class T> struct C : A<T>, P::B {
  int a() { namespace Z = P; return this->Z::B::m(); }
  int d() { using P::TB; return this->TB<int>::m(); }
  int u1() { using P::TD; return this->TD::m(); }
  int u2() { using P::AL; return this->AL::m(); }
  int u3() { using P::AT; return this->AT<int>::m(); }
  int u4() { using P::B; return this->B::m(); }
  int u5() { typedef P::B X; return this->X::m(); }
  int u6() { using X = P::B; return this->X::m(); }
  int u7() { using P::W; return this->W::m(); }
};
template <class T> int l(T) { struct L : P::B {} l; namespace Z = P; return l.Z::B::m(); }
template <class T> int f(T t) { namespace Z = P; return t.Z::B::m(); }
struct D : P::B {};
int main() { C<int> c; return c.a() + c.d() + c.u1() + c.u2() + c.u3() + c.u4() + c.u5() + c.u6() + c.u7() + l(1) + f(D{}); }
";

/// The records of [`BLOCK`].
#[test]
fn block_scope_names() {
    for target in TARGETS {
        each_mode_with("def_only_block", BLOCK, false, target, |fe, what| {
            assert_eq!(
                def_only(fe),
                [
                    "4 Z dependent-base yes: C::a->Z",
                    "4 B dependent-base yes: P->P::B",
                    "5 TB dependent-base yes: C::d->TB",
                    "6 TD dependent-base yes: C::u1->TD",
                    "7 AL dependent-base yes: C::u2->AL",
                    "8 AT dependent-base yes: C::u3->AT",
                    "12 W dependent-base yes: C::u7->W",
                    "14 Z templated-class no: l->Z",
                    "14 B templated-class no: P->P::B",
                    "15 Z dependent-object unknown: f->Z",
                    "15 B dependent-object unknown: P->P::B",
                ],
                "{what}"
            );
            for (id, set) in fe.ast.written_refs.def_only_entries() {
                let scope = fe.ast.decls.get(set.routes[0].scope).kind();
                let first = fe.ast.written_refs.get(id).qualifier.link() == QualLink::None;
                let block = matches!(scope, DeclKind::Function | DeclKind::CXXMethod);
                assert_eq!(block, first, "{what}: {scope:?}");
            }
        });
    }
}

/// The known limit of WP-5949, which changes this line on purpose: the
/// object's class finds the class template `TB` itself, through its base
/// `P::TB<int>`, and the record has the block's using-declaration all the
/// same. For a class, a typedef and an alias it has none
/// ([`block_names_that_the_object_class_finds`]).
#[test]
fn class_template_that_the_object_class_finds() {
    let src = "\
namespace P { template <class T> struct TB { int m() { return 2; } }; }
template <class T> struct A {};
template <class T> struct C : A<T>, P::TB<int> { int d() { using P::TB; return this->TB<int>::m(); } };
int main() { return C<int>{}.d(); }
";
    for target in TARGETS {
        each_mode_with("def_only_block_limit", src, false, target, |fe, what| {
            assert_eq!(def_only(fe), ["3 TB dependent-base yes: C::d->TB"], "{what}");
        });
    }
}

/// A block's using-declaration of a name that the object's class finds
/// itself, as an injected-class-name, as a member of a base or as its own
/// member: the component names the class's declaration and has no record.
#[test]
fn block_names_that_the_object_class_finds() {
    let src = "\
namespace P { struct B { int m() { return 1; } }; typedef B TD; using AL = B; template <class T> struct TB { int m() { return 2; } }; template <class T> using AT = TB<T>; }
template <class T> struct A {};
struct M { typedef P::B TD; using AL = P::B; template <class T> using AT = P::TB<T>; };
template <class T> struct C : A<T>, P::B, P::TB<int>, M {
  int t0() { using P::B; return this->B::m(); }
  int t1() { using P::TD; return this->TD::m(); }
  int t2() { using P::AL; return this->AL::m(); }
  int t3() { using P::AT; return this->AT<int>::m(); }
};
template <class T> struct E : A<T>, P::B, P::TB<int> {
  typedef P::B TD; using AL = P::B; template <class U> using AT = P::TB<U>;
  int t1() { using P::TD; return this->TD::m(); }
  int t2() { using P::AL; return this->AL::m(); }
  int t3() { using P::AT; return this->AT<int>::m(); }
};
int main() { C<int> c; E<int> e; return c.t0() + c.t1() + c.t2() + c.t3() + e.t1() + e.t2() + e.t3(); }
";
    for target in TARGETS {
        each_mode_with("def_only_block_class", src, false, target, |fe, what| {
            assert_eq!(def_only(fe), [""; 0], "{what}");
            let named: Vec<String> = fe
                .ast
                .written_refs
                .iter()
                .filter(|(_, r)| r.role == RefRole::Nns && r.qualifier.link() == QualLink::None)
                .filter_map(|(_, r)| {
                    let line = fe.sm.line_col(fe.sm.spelling_loc(r.range.lo)).unwrap().line;
                    let text = fe.sm.span_text(r.range).unwrap();
                    (text != "P")
                        .then(|| format!("{line} {text}: {}", name(fe.ast, r.entity.unwrap())))
                })
                .collect();
            let want = [
                "5 B: P::B",
                "6 TD: M::TD",
                "7 AL: M::AL",
                "8 AT: M::AT",
                "12 TD: E::TD",
                "13 AL: E::AL",
                "14 AT: E::AT",
            ];
            assert_eq!(named, want, "{what}");
        });
    }
}

/// An object of dependent type.
#[test]
fn dependent_object() {
    expect(
        "def_only_object",
        "\
namespace legacy { struct B { int m() { return 4; } }; }
namespace AL = legacy;
struct D : legacy::B {};
template <class T> int dot(T t) { return t.legacy::B::m(); }
template <class T> int arrow(T *t) { return t->AL::B::m(); }
int main() { D d; return dot(d) + arrow(&d); }
",
        false,
        &[
            "4 legacy dependent-object unknown: ::->legacy",
            "4 B dependent-object unknown: legacy->legacy::B",
            "5 AL dependent-object unknown: ::->AL",
            "5 B dependent-object unknown: legacy->legacy::B",
        ],
    );
}

/// The order of the forms: a local class with a dependent base is
/// `TemplatedClass` outside its members and `DependentBase` in them.
#[test]
fn first_reason_is_recorded() {
    expect(
        "def_only_order",
        "\
namespace legacy { struct B { int m() { return 4; } }; }
template <class T> struct A {};
template <class T> int g(T) {
  struct L : A<T>, legacy::B {
    int in() { return this->legacy::B::m(); }
  } l;
  return l.in() + l.legacy::B::m();
}
int main() { return g(1); }
",
        false,
        &[
            "5 legacy dependent-base yes: ::->legacy",
            "5 B dependent-base yes: legacy->legacy::B",
            "7 legacy templated-class yes: ::->legacy",
            "7 B templated-class yes: legacy->legacy::B",
        ],
    );
    assert!(DefOnlySite::ALL.is_sorted());
}

/// A class template named first, on an object of dependent type or of a
/// local or member class of the template: the row and its entity are there,
/// but no route and no record, whatever the arguments are. Before WP-5523 the
/// row had a route if the argument list held a qualified name or a
/// `decltype`, and none otherwise. The names inside the argument list keep
/// their proven routes.
#[test]
fn template_named_first_has_a_row_and_no_record() {
    let src = "\
namespace In { struct Tg {}; }
struct Tag {};
template <class T> struct X { static int k() { return 1; } };
template <class T> int g(T *d) { return d->X<In::Tg>::k(); }
template <class T> int h(T *d) { return d->X<Tag>::k(); }
template <class T> int lq(T) { struct L : T, X<In::Tg>, X<Tag> {}; L l;
  int a = l.X<In::Tg>::k();
  int b = l.X<Tag>::k();
  return a + b; }
template <class T> int e(T *d) { return d->X<decltype(In::Tg())>::k(); }
template <class T> struct C { struct M : X<In::Tg> {};
  int f() { M m; return m.template X<In::Tg>::k(); } };
struct D : X<In::Tg>, X<Tag> {};
struct Empty {};
int main() { D d; return g(&d) + h(&d) + lq(Empty()) + e(&d) + C<int>{}.f(); }
";
    each_mode("def_only_template_first", src, false, |fe, what| {
        assert_eq!(def_only(fe), [""; 0], "{what}");
        let (ast, refs) = (fe.ast, &fe.ast.written_refs);
        let mut got = Vec::new();
        for (id, r) in refs.iter() {
            let line = fe.sm.line_col(fe.sm.spelling_loc(r.range.lo)).unwrap().line;
            let text = fe.sm.span_text(r.range).unwrap();
            if ![4, 5, 7, 8, 10, 12].contains(&line) || !["X", "In", "Tg"].contains(&text) {
                continue;
            }
            let entity = name(ast, r.entity.unwrap());
            let routes: Vec<_> = refs
                .routes(id)
                .iter()
                .map(|route| {
                    let scope = match route.kind {
                        RouteKind::Ordinary { scope, .. } => scope,
                        RouteKind::Qualified { ns, .. } => ns,
                        ref other => panic!("{what}: {other:?}"),
                    };
                    format!("{}->{}", name(ast, scope), name(ast, route.found))
                })
                .collect();
            got.push(format!("{line} {entity} {:?} {}", refs.route_state(id), routes.join(", ")));
        }
        let mut want = Vec::new();
        for (line, qualified) in
            [(4, true), (5, false), (7, true), (8, false), (10, true), (12, true)]
        {
            if qualified {
                want.push(format!("{line} In Complete ::->In"));
                want.push(format!("{line} In::Tg Complete In->In::Tg"));
            }
            want.push(format!("{line} X NotInScope "));
        }
        assert_eq!(got, want, "{what}");
    });
}

/// No record where the routes are proven, or where the object's class has
/// the name: no dependent base, a concrete object, an injected-class-name.
#[test]
fn proven_and_class_names_have_none() {
    each_mode(
        "def_only_none",
        "\
namespace legacy { struct B { int m() { return 4; } }; }
template <class T> struct A {};
template <class T> struct C : legacy::B { int g() { return this->legacy::B::m(); } };
struct D : legacy::B {};
using namespace legacy;
template <class T> struct E : A<T>, B { int g() { return this->B::m(); } };
int main() { D d; return d.legacy::B::m() + C<int>{}.g() + E<int>{}.g(); }
",
        false,
        |fe, what| {
            assert_eq!(def_only(fe), [""; 0], "{what}");
            let refs = &fe.ast.written_refs;
            let proven = refs
                .iter()
                .filter(|&(id, r)| {
                    r.role == RefRole::Nns && refs.route_state(id) == RouteState::Complete
                })
                .count();
            assert!(proven >= 4, "{what}: {proven}");
        },
    );
}

/// Runs kiln++ in `dir` and returns its standard output.
fn kiln(dir: &std::path::Path, args: &[&str]) -> (String, String) {
    let bin = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let out = std::process::Command::new(bin).current_dir(dir).args(args).output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    assert!(out.status.success(), "kiln++ {args:?}: {}", text(&out.stderr));
    (text(&out.stdout), text(&out.stderr))
}

/// The `def-only=` fields of a dump, in order.
fn fields(dump: &str) -> Vec<String> {
    dump.lines()
        .filter_map(|l| {
            let f = l.split(' ').find(|w| w.starts_with("def-only="))?;
            assert!(!l.contains("routes="), "both kinds on one line: {l}");
            Some(f.to_owned())
        })
        .collect()
}

/// The dump lines with a `def-only=` field at both levels, in order.
fn dump_lines(label: &str, src: &str) -> [Vec<String>; 2] {
    let dir = scratch(label);
    std::fs::write(dir.join("t.cpp"), src).unwrap();
    ["-fclang-compat=19", "-fclang-compat=22"].map(|level| {
        let args =
            ["-std=c++20", TARGET, level, "-fsyntax-only", "-fkiln-dump-written-refs", "t.cpp"];
        let out = kiln(&dir, &args).0;
        out.lines().filter(|l| l.contains(" def-only=")).map(|l| l.trim().to_owned()).collect()
    })
}

/// Whether the object's class has a dependent base, apart from the site
/// form: member classes, local classes, a class with no definition yet, a
/// base of a base, and a class template that is a base of its own member. A
/// `this->` row whose class has a dependent base says yes; one whose class
/// has none keeps its proven routes. No program can ask in the class's own
/// base clause: clang and g++ reject `((R *)nullptr)->legacy::B::m()` there.
#[test]
fn object_dependent_base() {
    let want = [
        "9:25-9:31  nns  'legacy' -> legacy@1:11 in=A::n@9:7 def-only=templated-class,base=yes:ord(::->legacy@1:11)",
        "9:33-9:34  nns  'B' -> legacy::B@1:27 q=9:25 in=A::n@9:7 def-only=templated-class,base=yes:qual(legacy@1:11->legacy::B@1:27)",
        "10:25-10:31  nns  'legacy' -> legacy@1:11 in=A::p@10:7 def-only=templated-class,base=no:ord(::->legacy@1:11)",
        "10:33-10:34  nns  'B' -> legacy::B@1:27 q=10:25 in=A::p@10:7 def-only=templated-class,base=no:qual(legacy@1:11->legacy::B@1:27)",
        "11:25-11:31  nns  'legacy' -> legacy@1:11 in=A::q@11:7 def-only=templated-class,base=yes:ord(::->legacy@1:11)",
        "11:33-11:34  nns  'B' -> legacy::B@1:27 q=11:25 in=A::q@11:7 def-only=templated-class,base=yes:qual(legacy@1:11->legacy::B@1:27)",
        "12:25-12:31  nns  'legacy' -> legacy@1:11 in=A::r@12:7 def-only=templated-class,base=yes:ord(::->legacy@1:11)",
        "12:33-12:34  nns  'B' -> legacy::B@1:27 q=12:25 in=A::r@12:7 def-only=templated-class,base=yes:qual(legacy@1:11->legacy::B@1:27)",
        "13:27-13:33  nns  'legacy' -> legacy@1:11 in=A::f@13:7 def-only=templated-class,base=unknown:ord(::->legacy@1:11)",
        "13:35-13:36  nns  'B' -> legacy::B@1:27 q=13:27 in=A::f@13:7 def-only=templated-class,base=unknown:qual(legacy@1:11->legacy::B@1:27)",
        "16:68-16:74  nns  'legacy' -> legacy@1:11 in=A::O::o@16:48 def-only=dependent-base,base=yes:ord(::->legacy@1:11)",
        "16:76-16:77  nns  'B' -> legacy::B@1:27 q=16:68 in=A::O::o@16:48 def-only=dependent-base,base=yes:qual(legacy@1:11->legacy::B@1:27)",
        "17:70-17:76  nns  'legacy' -> legacy@1:11 in=member@17:24 def-only=dependent-object,base=unknown:ord(::->legacy@1:11)",
        "17:78-17:79  nns  'B' -> legacy::B@1:27 q=17:70 in=member@17:24 def-only=dependent-object,base=unknown:qual(legacy@1:11->legacy::B@1:27)",
        "17:89-17:95  nns  'legacy' -> legacy@1:11 in=member@17:24 def-only=dependent-object,base=unknown:ord(::->legacy@1:11)",
        "17:97-17:98  nns  'B' -> legacy::B@1:27 q=17:89 in=member@17:24 def-only=dependent-object,base=unknown:qual(legacy@1:11->legacy::B@1:27)",
        "20:29-20:35  nns  'legacy' -> legacy@1:11 in=D::self@20:7 def-only=dependent-base,base=yes:ord(::->legacy@1:11)",
        "20:37-20:38  nns  'B' -> legacy::B@1:27 q=20:29 in=D::self@20:7 def-only=dependent-base,base=yes:qual(legacy@1:11->legacy::B@1:27)",
        "22:67-22:73  nns  'legacy' -> legacy@1:11 in=D::O::o@22:48 def-only=dependent-base,base=yes:ord(::->legacy@1:11)",
        "22:75-22:76  nns  'B' -> legacy::B@1:27 q=22:67 in=D::O::o@22:48 def-only=dependent-base,base=yes:qual(legacy@1:11->legacy::B@1:27)",
        "27:12-27:18  nns  'legacy' -> legacy@1:11 in=local@23:24 def-only=templated-class,base=yes:ord(::->legacy@1:11)",
        "27:20-27:21  nns  'B' -> legacy::B@1:27 q=27:12 in=local@23:24 def-only=templated-class,base=yes:qual(legacy@1:11->legacy::B@1:27)",
        "27:31-27:37  nns  'legacy' -> legacy@1:11 in=local@23:24 def-only=templated-class,base=no:ord(::->legacy@1:11)",
        "27:39-27:40  nns  'B' -> legacy::B@1:27 q=27:31 in=local@23:24 def-only=templated-class,base=no:qual(legacy@1:11->legacy::B@1:27)",
        "27:50-27:56  nns  'legacy' -> legacy@1:11 in=local@23:24 def-only=templated-class,base=yes:ord(::->legacy@1:11)",
        "27:58-27:59  nns  'B' -> legacy::B@1:27 q=27:50 in=local@23:24 def-only=templated-class,base=yes:qual(legacy@1:11->legacy::B@1:27)",
        "27:69-27:75  nns  'legacy' -> legacy@1:11 in=local@23:24 def-only=dependent-object,base=unknown:ord(::->legacy@1:11)",
        "27:77-27:78  nns  'B' -> legacy::B@1:27 q=27:69 in=local@23:24 def-only=dependent-object,base=unknown:qual(legacy@1:11->legacy::B@1:27)",
        "29:76-29:82  nns  'legacy' -> legacy@1:11 in=Pk::s@29:57 def-only=dependent-base,base=yes:ord(::->legacy@1:11)",
        "29:84-29:85  nns  'B' -> legacy::B@1:27 q=29:76 in=Pk::s@29:57 def-only=dependent-base,base=yes:qual(legacy@1:11->legacy::B@1:27)",
    ];
    for got in dump_lines("def_only_object_base", OBJECT_BASE) {
        assert_eq!(got, want);
    }
}

const OBJECT_BASE: &str = "\
namespace legacy { struct B { int m() { return 1; } }; }
template <class T> struct A : legacy::B {
  struct N : T, legacy::B {};
  struct P : legacy::B {};
  struct Q : N {};
  struct R : P {};
  struct F;
  struct O;
  int n(N o) { return o.legacy::B::m(); }
  int p(P o) { return o.legacy::B::m(); }
  int q(Q o) { return o.legacy::B::m(); }
  int r(R o) { return o.legacy::B::m(); }
  int f(F *o) { return o->legacy::B::m(); }
  int self() { return this->legacy::B::m(); }
};
template <class T> struct A<T>::O : A<T> { int o(O *o) { return o->legacy::B::m(); } };
template <class T> int member(typename A<T>::O o, A<T> a) { return o.legacy::B::m() + a.legacy::B::m(); }
template <class T> struct D : T, legacy::B {
  struct O;
  int self() { return this->legacy::B::m(); }
};
template <class T> struct D<T>::O : D<T> { int o() { return this->legacy::B::m(); } };
template <class T> int local(T t) {
  struct L : T, legacy::B {} l;
  struct K : legacy::B {} k;
  struct M : L {} m;
  return l.legacy::B::m() + k.legacy::B::m() + m.legacy::B::m() + t.legacy::B::m();
}
template <class... T> struct Pk : T..., legacy::B { int s() { return this->legacy::B::m(); } };
int main() { return 0; }
";

/// A name that a specialization finds in the dependent base: `l.In::IB` is
/// `T`'s for clang. The records say that the object's class has a dependent
/// base, and only the class without one says no.
#[test]
fn object_dependent_base_tells_a_hidden_name() {
    let want = [
        "3:70-3:72  nns  'In' -> In@1:11 in=base@3:24 def-only=templated-class,base=yes:ord(::->In@1:11)",
        "3:74-3:76  nns  'IB' -> In::IB@1:23 q=3:70 in=base@3:24 def-only=templated-class,base=yes:qual(In@1:11->In::IB@1:23)",
        "6:27-6:29  nns  'In' -> In@1:11 in=Nested::f@6:7 def-only=templated-class,base=yes:ord(::->In@1:11)",
        "6:31-6:33  nns  'IB' -> In::IB@1:23 q=6:27 in=Nested::f@6:7 def-only=templated-class,base=yes:qual(In@1:11->In::IB@1:23)",
        "8:74-8:80  nns  'legacy' -> legacy@2:11 in=space@8:24 def-only=templated-class,base=yes:ord(::->legacy@2:11)",
        "8:82-8:83  nns  'B' -> legacy::B@2:27 q=8:74 in=space@8:24 def-only=templated-class,base=yes:qual(legacy@2:11->legacy::B@2:27)",
        "9:71-9:77  nns  'legacy' -> legacy@2:11 in=right@9:24 def-only=templated-class,base=no:ord(::->legacy@2:11)",
        "9:79-9:80  nns  'B' -> legacy::B@2:27 q=9:71 in=right@9:24 def-only=templated-class,base=no:qual(legacy@2:11->legacy::B@2:27)",
    ];
    for got in dump_lines("def_only_hidden", HIDDEN) {
        assert_eq!(got, want);
    }
}

const HIDDEN: &str = "\
namespace In { struct IB { int m() { return 4; } }; }
namespace legacy { struct B { int m() { return 4; } }; }
template <class T> int base(T) { struct L : T, In::IB {} l; return l.In::IB::m(); }
template <class T> struct Nested {
  struct L : T, In::IB {};
  int f() { L l; return l.In::IB::m(); }
};
template <class T> int space(T) { struct L : T, legacy::B {} l; return l.legacy::B::m(); }
template <class T> int right(T) { struct L : legacy::B {} l; return l.legacy::B::m(); }
int main() { return 0; }
";

/// The text, a PCH, a replayed module unit and a module's declaration image
/// give the same records ([`carried`]).
#[test]
fn carried_like_the_text() {
    let use_of = "int use(C<int> c) { return c.dot(); }\n";
    carried("def_only_carried", FORMS.split("int main()").next().unwrap(), use_of, 19);
}

/// As [`carried_like_the_text`] for the names found in a block. The image
/// carries the shadows of a using-declaration in a block (WP-6501), which
/// some of the rows name; the second unit has none.
#[test]
fn block_scope_names_are_carried() {
    let body = BLOCK.split("int main()").next().unwrap();
    let use_of = "int use(C<int> c) { return c.a(); }\n";
    carried("def_only_carried_block", body, use_of, 11);
    let aliases: String =
        body.split_inclusive('\n').filter(|l| !l.contains("{ using P::")).collect();
    carried("def_only_carried_alias", &aliases, use_of, 6);
}

/// As [`carried_like_the_text`] for every dependent-base answer.
/// A member of `A<T>::O` and of `D<T>::O` is defined outside the export
/// declaration that declares the class template: the scope is the
/// translation unit there too (WP-5997).
#[test]
fn object_dependent_base_is_carried() {
    let body = OBJECT_BASE.split("int main()").next().unwrap();
    let use_of = "int use() { return legacy::B{}.m(); }\n";
    carried("def_only_carried_base", body, use_of, 30);
}

/// One of two routes goes through a using-directive in an unnamed namespace,
/// which the declaration image does not carry: the record of an import from
/// the image is incomplete, not a complete one with the other route. The
/// replayed unit has both routes.
#[test]
fn route_the_image_does_not_carry() {
    let dir = scratch("def_only_uncarried");
    let unit = "\
export module m;
export namespace l1 { struct B { int m(); }; }
export namespace l2 { using l1::B; }
namespace w { namespace { using namespace l1; } using namespace l2; }
export template <class T> int f(T t) { return t.w::B::m(); }
";
    std::fs::write(dir.join("m.cppm"), unit).unwrap();
    std::fs::write(dir.join("imp.cpp"), "import m;\n").unwrap();
    let object = "def-only=dependent-object,base=unknown:";
    let imported = "imported 'm' from its declaration image";
    for target in TARGETS {
        for level in ["-fclang-compat=19", "-fclang-compat=22"] {
            for keys in [&[][..], &["-fkiln-written-ref-keys"][..]] {
                let base = [&["-std=c++20", level, "-fkiln-written-refs", "-v"], target, keys];
                let base = base.concat();
                let what = format!("{base:?}");
                let read = |image: &[&str]| {
                    let unit = ["--precompile", "m.cppm", "-o", "m.pcm"];
                    kiln(&dir, &[&base[..], image, &unit].concat());
                    let import = ["-fsyntax-only", "-fkiln-dump-written-refs", "imp.cpp"];
                    let file = ["-fmodule-file=m=m.pcm"];
                    let (out, err) = kiln(&dir, &[&base[..], image, &file, &import].concat());
                    assert_eq!(err.contains(imported), !image.is_empty(), "{what}: {err}");
                    fields(&out)
                };
                let (replayed, image) = (read(&[]), read(&["-fkiln-bmi-image"]));
                assert_eq!((replayed.len(), image.len()), (2, 2), "{what}: {replayed:?} {image:?}");
                assert_eq!(image[0], replayed[0], "{what}");
                assert!(replayed[1].starts_with(object), "{what}: {replayed:?}");
                assert_eq!(replayed[1].matches("qual(").count(), 2, "{what}: {replayed:?}");
                assert_eq!(image[1], format!("{object}incomplete"), "{what}");
            }
        }
    }
}

/// A written name that is a using-declaration in a member function of a
/// local class, which the image does not carry: the unit has no image.
#[test]
fn a_name_the_image_does_not_carry() {
    let dir = scratch("def_only_local_class");
    let unit = "export module m;\nnamespace n { int size(int); }\nexport inline int f() {\n\
                struct L { int h() { using n::size; return size(1); } }; return L().h(); }\n";
    std::fs::write(dir.join("m.cppm"), unit).unwrap();
    let refused = "no declaration image: a written name of a declaration the image does not carry";
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        let base = ["-std=c++20", TARGET, level, "-fkiln-written-refs", "-fkiln-bmi-image", "-v"];
        let write = ["--precompile", "m.cppm", "-o", "m.pcm"];
        let (_, err) = kiln(&dir, &[&base[..], &write].concat());
        assert!(err.contains(refused), "{level}: {err}");
    }
}

/// Compares the records of `body` read as text, from a PCH, from a replayed
/// module unit and from its declaration image, at both levels, with and
/// without keys: the whole dump line of each, every position included, with
/// only the name of the file replaced.
fn carried(label: &str, body: &str, use_of: &str, count: usize) {
    let dir = scratch(label);
    // Every line of `body` has the same line and columns in both files.
    std::fs::write(dir.join("h.h"), format!("\n{body}")).unwrap();
    std::fs::write(dir.join("m.cppm"), exported(body)).unwrap();
    std::fs::write(dir.join("text.cpp"), format!("#include \"h.h\"\n{use_of}")).unwrap();
    std::fs::write(dir.join("use.cpp"), use_of).unwrap();
    std::fs::write(dir.join("imp.cpp"), format!("import m;\n{use_of}")).unwrap();
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        for keys in [&[][..], &["-fkiln-written-ref-keys"][..]] {
            let base = [&["-std=c++20", TARGET, level, "-fkiln-written-refs"][..], keys].concat();
            let run = |args: &[&str]| kiln(&dir, &[&base[..], args].concat());
            let dump = ["-fsyntax-only", "-fkiln-dump-written-refs", "-v"];
            let read = |args: &[&str], used: &str| -> Vec<String> {
                let (out, err) = run(&[&dump[..], args].concat());
                assert!(err.contains(used), "{level} {args:?}: {err}");
                let records = out.lines().filter(|l| l.contains(" def-only="));
                records.map(|l| l.trim().replace("m.cppm:", "h.h:")).collect()
            };
            let text = read(&["text.cpp"], "");
            assert_eq!(text.len(), count, "{text:?}");
            run(&["-x", "c++-header", "h.h", "-o", "h.pch"]);
            let pch = read(&["-include-pch", "h.pch", "use.cpp"], "snapshot");
            assert_eq!(pch, text, "{level} {keys:?} PCH");
            run(&["--precompile", "m.cppm", "-o", "m.pcm"]);
            let at_import = ["-fmodule-file=m=m.pcm", "imp.cpp"];
            let replayed = read(&at_import, "");
            assert_eq!(replayed, text, "{level} {keys:?} replayed unit");
            run(&["-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
            let image = read(
                &[&["-fkiln-bmi-image"][..], &at_import].concat(),
                "imported 'm' from its declaration image",
            );
            assert_eq!(image, replayed, "{level} {keys:?} image");
        }
    }
}

/// A module unit that exports `body`, whose lines start at line 2.
fn exported(body: &str) -> String {
    let mut out = "export module m; export {".to_owned();
    for line in body.lines() {
        // A member class is not declared at namespace scope.
        let outside = line.contains(">::O : ");
        let (before, after) = if outside { (" }", " export {") } else { ("", "") };
        for part in [before, "\n", line, after] {
            out += part;
        }
    }
    out + "\n}\n"
}
