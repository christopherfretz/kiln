//! What an instantiation finds in the object's class for the first name of
//! a member-access qualifier, and the requalification answers it takes back
//! (spec/ast.md §18.16.10, WP-5770).

#![forbid(unsafe_code)]

#[path = "object_lookups/guards.rs"]
mod guards;
mod scratch;

use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_ast::written_refs::{QualLink, RefRole, WrittenRefId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    RequalReason, RequalSession, placement_certificate, projected_respell_target,
    requal_admissible, respell_admissible, respell_admissible_projected,
    respell_admissible_written,
};
use kiln_source::Span;
use kiln_source::symbol::Symbol;
use scratch::scratch;

const TARGET: &str = "--target=x86_64-unknown-linux-gnu";

/// Parses `src` at both compatibility levels, in C++17, 20 and 23.
fn each_mode(label: &str, src: &str, check: impl Fn(&FrontEnd<'_, '_>, &str) + Sync) {
    each_mode_of(&["17", "20", "23"], label, src, check);
}

/// [`each_mode`] in the standards `stds`.
fn each_mode_of(
    stds: &[&str],
    label: &str,
    src: &str,
    check: impl Fn(&FrontEnd<'_, '_>, &str) + Sync,
) {
    each_mode_with(stds, &[], 0, label, src, check);
}

/// [`each_mode_of`] with the options `flags`, in a program with `errors` errors.
fn each_mode_with(
    stds: &[&str],
    flags: &[&str],
    errors: u32,
    label: &str,
    src: &str,
    check: impl Fn(&FrontEnd<'_, '_>, &str) + Sync,
) {
    let dir = scratch(label);
    let main = dir.join("t.cpp");
    std::fs::write(&main, src).unwrap();
    for level in ["19", "22"] {
        for std in stds {
            let what = format!("{label}, level {level}, C++{std}");
            let mut args = vec![
                format!("-std=c++{std}"),
                TARGET.to_owned(),
                format!("-fclang-compat={level}"),
                "-fsyntax-only".to_owned(),
                main.to_str().unwrap().to_owned(),
            ];
            args.extend(flags.iter().map(|&flag| flag.to_owned()));
            let mut opts = FrontEndOptions::default();
            opts.written_refs = true;
            opts.pp_record = true;
            opts.written_ref_keys = true;
            opts.decl_extents = true;
            opts.pp_record_scope = kiln_pp::PpRecordScope::Full;
            opts.token_table = true;
            opts.record_lookups = true;
            let report = run_front_end("kiln++", &args, opts, |fe| check(fe, &what)).unwrap();
            assert_eq!(report.errors, errors, "{what}: {:?}", report.first_error);
        }
    }
}

/// `<line> <name>: <args>=<outcome>[(<entity>)]; ...; gaps` of every site,
/// from the API, the rows sorted.
fn sites(fe: &FrontEnd<'_, '_>) -> Vec<String> {
    let ast = fe.ast;
    let names = kiln_ast::dump::AstNames::new(ast);
    ast.written_refs
        .object_sites()
        .map(|(id, site)| {
            let row = ast.written_refs.get(id);
            let line = fe.sm.line_col(fe.sm.spelling_loc(row.range.lo)).unwrap().line;
            let text = fe.sm.span_text(row.range).unwrap();
            let mut items: Vec<String> = site
                .rows()
                .iter()
                .zip(ast.object_lookup_keys(fe.sm, id))
                .map(|(r, key)| {
                    let args = key.map_or("no key".to_owned(), |k| k.args);
                    let entity = r.entity.map(|d| format!("({})", names.decl_key(d)));
                    format!("{args}={}{}", r.outcome.name(), entity.unwrap_or_default())
                })
                .collect();
            items.sort();
            if !site.gaps().is_empty() {
                items.push(format!("gaps {}", site.gaps().bits()));
            }
            format!("{line} {text}: {}", items.join("; "))
        })
        .collect()
}

#[track_caller]
fn expect(label: &str, src: &str, want: &[&str]) {
    each_mode(label, src, |fe, what| assert_eq!(sites(fe), want, "{what}"));
}

/// The entry of the last `Nns` component `text` on `line`.
fn component(fe: &FrontEnd<'_, '_>, line: u32, text: &str) -> WrittenRefId {
    let found = fe.ast.written_refs.iter().filter(|(_, r)| {
        r.role == RefRole::Nns
            && fe.sm.span_text(r.range) == Some(text)
            && fe.sm.line_col(fe.sm.spelling_loc(r.range.lo)).unwrap().line == line
    });
    found.last().unwrap_or_else(|| panic!("{line} {text}")).0
}

/// Every query that can answer `Ok` for component `id`, with its name.
fn answers(fe: &FrontEnd<'_, '_>, id: WrittenRefId) -> Vec<(String, Result<(), RequalReason>)> {
    let session =
        RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
    let tu = NsRef::Real(fe.ast.tu);
    let name = fe.ast.symbols().intern(fe.sm.span_text(fe.ast.written_refs.get(id).range).unwrap());
    let mut out = vec![("owner".to_owned(), session.projected_ref_owner(id).map(|_| ()))];
    for rooted in [false, true] {
        out.push((
            format!("requal {rooted}"),
            requal_admissible(&session, id, tu, rooted).map(|_| ()),
        ));
        for replaced in [0, 1] {
            let what = format!("{replaced} {rooted}");
            out.push((
                format!("respell {what}"),
                respell_admissible(&session, id, replaced, tu, rooted).map(|_| ()),
            ));
            out.push((
                format!("projected {what}"),
                respell_admissible_projected(&session, id, replaced, rooted).map(|_| ()),
            ));
            out.push((
                format!("written {what}"),
                respell_admissible_written(&session, id, replaced, tu, &[name], rooted),
            ));
        }
    }
    for replaced in [0, 1] {
        out.push((
            format!("target {replaced}"),
            projected_respell_target(&session, id, replaced).map(|_| ()),
        ));
    }
    out
}

/// No query answers `Ok` for `id`, and `reason` is the word of each that
/// answered `Ok` before the record.
fn assert_refused(fe: &FrontEnd<'_, '_>, id: WrittenRefId, reason: RequalReason, what: &str) {
    let got = answers(fe, id);
    for (query, answer) in &got {
        assert!(answer.is_err(), "{what}, {query}: {got:?}");
    }
    assert!(got.iter().any(|(_, a)| *a == Err(reason)), "{what}: {got:?}");
}

/// The first of these programs is reduced from real code: a type name
/// (`typedef`) as the first name on a local class with a dependent base.
/// Clang 19 and 22 return 50, g++ 13 and 14 return 4; with `l.::legacy::AL`
/// all return 4.
const TYPEDEF_FIRST: &str = "\
namespace legacy { struct B { int m() { return 4; } }; struct OB { int m() { return 50; } }; typedef B AL; }
namespace legacy { struct H : OB { typedef OB AL; };
template <class T> int f(T) { struct L : T, legacy::B {} l; return l.AL::m(); } }
int main() { return legacy::f(legacy::H{}); }
";

#[test]
fn a_typedef_as_first_name() {
    expect("object_lookup_typedef", TYPEDEF_FIRST, &["3 AL: <legacy::H>=different(legacy::OB)"]);
    each_mode("object_lookup_typedef_query", TYPEDEF_FIRST, |fe, what| {
        assert_refused(fe, component(fe, 3, "AL"), RequalReason::DependentMemberQualifier, what);
    });
}

/// Every outcome on an object of dependent type (`d`) and of a local class
/// (`l`): the class has no such name, the same entity, another one (a class,
/// a typedef, a type that is no class), and two bases that disagree. The
/// last two are errors, as in Clang 19 and 22, and keep their rows.
const OUTCOMES: &str = "\
namespace legacy { struct B { int m() { return 4; } }; }
struct OB { int m() { return 50; } };
struct None {};
struct Other : OB { struct legacy { typedef OB B; }; };
struct Same { typedef legacy::B B; };
using Base = legacy::B;
struct SameBase { typedef legacy::B Base; };
struct NoScope { typedef int Base; };
struct Two1 { typedef OB Base; };
struct Two2 { typedef None Base; };
struct Two : Two1, Two2 {};
struct Derived : legacy::B {};
template <class T> int ns(T) { struct L : T, legacy::B {} l; return l.legacy::B::m(); }
template <class T> int ty(T) { struct L : T, legacy::B {} l; return l.Base::m(); }
template <class T> int d(T t) { return t.legacy::B::m(); }
int main() { return ns(None{}) + ns(Other{}) + ty(None{}) + ty(SameBase{}) + ty(NoScope{}) + ty(Two{}) + d(Derived{}); }
";

#[test]
fn outcomes() {
    let want = [
        "13 legacy: <None>=not-found; <Other>=different(Other::legacy)",
        "14 Base: <NoScope>=different(NoScope::Base); <None>=not-found; \
         <SameBase>=same(legacy::B); <Two>=ambiguous",
        "15 legacy: <Derived>=not-found",
    ];
    let stds = &["17", "20", "23"];
    each_mode_with(stds, &[], 2, "object_lookup_outcomes", OUTCOMES, |fe, what| {
        assert_eq!(sites(fe), want, "{what}");
    });
}

/// A class without a dependent base: a member class that an explicit
/// specialization replaces, one that none in this unit replaces, one that
/// nothing instantiates, and a local class, which no specialization can
/// replace. The query keeps its answer for the last one.
const MEMBER_CLASS: &str = "\
namespace legacy { struct B { int m() { return 4; } }; }
struct OB { int m() { return 50; } };
template <class T> struct A { struct K : legacy::B {}; int f() { K k; return k.legacy::B::m(); } };
template <> struct A<int>::K : legacy::B, OB { struct legacy { typedef OB B; }; };
template <class T> struct C { struct K : legacy::B {}; int f() { K k; return k.legacy::B::m(); } };
template <class T> struct D { struct K : legacy::B {}; int f() { K k; return k.legacy::B::m(); } };
template <class T> int l(T) { struct L : legacy::B {} l; return l.legacy::B::m(); }
template <class T> int u(T) { struct L : legacy::B {} l; return l.legacy::B::m(); }
int main() { return A<int>{}.f() + A<char>{}.f() + C<int>{}.f() + l(0); }
";

#[test]
fn a_member_class_without_a_dependent_base() {
    expect(
        "object_lookup_member_class",
        MEMBER_CLASS,
        &[
            "3 legacy: <char>=not-found; <int>=different(A<int>::K::legacy)",
            "5 legacy: <int>=not-found",
            "6 legacy: ",
            "7 legacy: <int>=not-found",
            "8 legacy: ",
        ],
    );
    each_mode("object_lookup_member_class_query", MEMBER_CLASS, |fe, what| {
        for line in [3, 5, 6] {
            let id = component(fe, line, "legacy");
            assert_refused(fe, id, RequalReason::DependentMemberQualifier, what);
        }
        for line in [7, 8] {
            let got = answers(fe, component(fe, line, "legacy"));
            assert!(got.iter().any(|(_, a)| a.is_ok()), "{what}, line {line}: {got:?}");
        }
    });
}

/// Open objects whose access is not found among the dependent ones: a
/// template-id before a destructor name, where a specialization of `N::X` can
/// have a member `N`, and an unnamed member class, whose lookup is final in
/// fact.
#[test]
fn an_open_object_that_only_the_site_shows() {
    let src = "\
namespace N { struct B { int m(); }; template <class T> struct X { ~X(); }; }
template <class T> void d(N::X<T> *p) { p->N::template X<T>::~X(); }
template <class T> struct C { struct : N::B {} u; int f() { return u.N::B::m(); } };
";
    each_mode("object_lookup_only_the_site", src, |fe, what| {
        for line in [2, 3] {
            let id = component(fe, line, "N");
            assert_refused(fe, id, RequalReason::DependentMemberQualifier, what);
        }
    });
}

/// What the record does not cover: `operator->` and a template-id as first
/// component. Each instantiated site says so, and the
/// queries refuse. `decltype(...)::` is no name, so it is no site.
const NOT_COVERED: &str = "\
namespace legacy { struct B { int m() { return 4; } }; template <class T> struct X { int m() { return 4; } }; }
template <class T> struct P { T *p; T *operator->() { return p; } };
struct N {};
template <class T> int arrow(T) { struct L : T, legacy::B {} l; P<L> p{&l}; return p->legacy::B::m(); }
using legacy::X;
template <class T> int tid(T) { struct L : T, X<int> {} l; return l.X<int>::m(); }
template <class T> int dt(T) { struct L : T, legacy::B {} l; return l.decltype(legacy::B())::m(); }
int main() { return arrow(N{}) + tid(N{}) + dt(N{}); }
";

#[test]
fn forms_not_covered_refuse() {
    expect("object_lookup_not_covered", NOT_COVERED, &["4 legacy: gaps 1", "6 X: gaps 1"]);
    each_mode("object_lookup_not_covered_query", NOT_COVERED, |fe, what| {
        for (line, text) in [(4, "legacy"), (4, "B"), (6, "X")] {
            let got = answers(fe, component(fe, line, text));
            assert!(got.iter().all(|(_, a)| a.is_err()), "{what}, {line} {text}: {got:?}");
        }
        let refs = &fe.ast.written_refs;
        let mut seen = 0;
        for (id, r) in refs.iter() {
            if r.qualifier.link() == QualLink::Specifier {
                seen += 1;
                let got = answers(fe, id);
                assert!(got.iter().all(|(_, a)| a.is_err()), "{what}: {got:?}");
            }
        }
        assert_eq!(seen, 1, "{what}");
    });
}

/// The current instantiation, as `this->` and through a reference to
/// `*this`: every compiler keeps the definition's name, whichever name a class
/// behind `T` has, so the rows keep the answers they had. The answers for
/// `legacy::` renamed to `acme::`, unrooted and rooted, and the owner are the
/// ones kiln gave before the record.
#[test]
fn the_current_instantiation_keeps_its_answer() {
    let none = "Err(NoEvidence) Err(NoEvidence) Ok(Real)";
    let kept = "Err(NoEvidence) Ok(1) Ok(Real)";
    for (object, spelling, want) in [
        ("this->", "legacy", none),
        ("this->", "::legacy", kept),
        ("C &l = *this; l.", "legacy", none),
        ("C &l = *this; l.", "::legacy", kept),
    ] {
        for hidden in ["acme", "legacy"] {
            let (before, expr) = object.rsplit_once(' ').unwrap_or(("", object));
            let src = format!(
                "\
namespace legacy {{ struct Base {{ int m() {{ return 1; }} }}; }}
struct Own {{ int m() {{ return 2; }} }};
struct D : Own {{ struct {hidden} {{ using Base = Own; }}; }};
template <class T> struct C : T, legacy::Base {{ int f() {{ {before} return {expr}{spelling}::Base::m(); }} }};
int main() {{ return C<D>().f(); }}
"
            );
            let label = format!(
                "object_lookup_this_{hidden}_{}{}",
                before.len(),
                spelling.starts_with(':')
            );
            each_mode(&label, &src, |fe, what| {
                let ast = fe.ast;
                let acme = ast.symbols().intern("acme");
                let row = component(fe, 4, "legacy");
                assert!(ast.written_refs.object_site(row).is_some(), "{what}");
                let entity = ast.written_refs.get(row).entity.unwrap();
                let rename = [(entity, &[acme][..])];
                let edited = NsCounterfactual { rename_ns: &rename, ..NsCounterfactual::NONE };
                let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &edited);
                let ask = |rooted| {
                    let got = respell_admissible_projected(&session, row, 1, rooted);
                    format!("{:?}", got.map(|path| path.len()))
                };
                let owner = match session.projected_ref_owner(row) {
                    Ok(NsRef::Real(_)) => "Ok(Real)".to_owned(),
                    other => format!("{other:?}"),
                };
                assert_eq!(format!("{} {} {owner}", ask(false), ask(true)), want, "{what}: {src}");
            });
        }
    }
}

/// `this->` where the member can come from the dependent base: no query
/// answers `Ok`, `projected_respell_target` neither.
#[test]
fn the_current_instantiation_with_a_member_of_its_dependent_base() {
    let src = "\
namespace legacy { struct B { int m() { return 1; } }; }
struct Own { int m() { return 2; } };
struct D : legacy::B, Own { struct legacy { using B = Own; }; };
template <class T> struct S : T {
  int f() { return this->legacy::B::m(); }
  int g(S *p) { return p->legacy::B::m(); }
};
int main() { S<D> s; return s.f() + s.g(&s); }
";
    each_mode("object_lookup_this_dependent_member", src, |fe, what| {
        for line in [5, 6] {
            let row = component(fe, line, "legacy");
            assert_refused(fe, row, RequalReason::DependentMemberQualifier, what);
        }
    });
}

/// The same where one specialization has the namespace and another a member of
/// its base. Every compiler calls `legacy::B::m` in both; the rows say what the
/// class has, and no query takes them as evidence.
#[test]
fn the_current_instantiation_with_a_member_in_one_specialization() {
    let src = "\
namespace legacy { struct B { int m() { return 1; } }; }
struct D : legacy::B {};
struct H { struct legacy { struct B { int m() { return 2; } }; }; };
struct E : legacy::B, H, H::legacy::B {};
template <class T> struct C : T { int t() { return this->legacy::B::m(); } };
int u = C<D>{}.t() + C<E>{}.t();
";
    each_mode("object_lookup_this_two_specializations", src, |fe, what| {
        let row = component(fe, 5, "legacy");
        let site = fe.ast.written_refs.object_site(row).unwrap();
        let outcomes: Vec<_> = site.rows().iter().map(|r| r.outcome.name()).collect();
        assert_eq!(outcomes, ["not-found", "different"], "{what}");
        for text in ["legacy", "B"] {
            assert_refused(
                fe,
                component(fe, 5, text),
                RequalReason::DependentMemberQualifier,
                what,
            );
        }
    });
}

/// The current instantiation without a dependent base has the members of its
/// pattern: a new first name is looked up there, and nothing else changes.
#[test]
fn a_new_first_name_on_the_current_instantiation() {
    for (label, body) in [
        (
            "this",
            "template <class T> struct C : IB, $B { int f() { return this->In::IB::m(); } }; int g() { return C<int>().f(); }",
        ),
        (
            "star",
            "template <class T> struct C : IB, $B { int f() { return (*this).In::IB::m(); } }; int g() { return C<int>().f(); }",
        ),
        (
            "pointer",
            "template <class T> struct C : IB, $B { int f(C *p) { return p->In::IB::m(); } }; int g() { C<int> c; return c.f(&c); }",
        ),
        (
            "reference",
            "template <class T> struct C : IB, $B { int f(C &r) { return r.In::IB::m(); } }; int g() { C<int> c; return c.f(c); }",
        ),
        (
            "pointer_member",
            "template <class T> struct C : IB, $B { C *n = this; int f() { return n->In::IB::m(); } }; int g() { C<int> c; return c.f(); }",
        ),
        (
            "typedef",
            "template <class T> struct C : IB, $B { typedef C Self; int f(Self *p) { return p->In::IB::m(); } }; int g() { C<int> c; return c.f(&c); }",
        ),
        (
            "typedef_pointer",
            "template <class T> struct C : IB, $B { typedef C *Ptr; int f(Ptr p) { return p->In::IB::m(); } }; int g() { C<int> c; return c.f(&c); }",
        ),
        (
            "pointer_to_const",
            "namespace acme::In { struct CB { int m() const { return 1; } }; } template <class T> struct C : acme::In::CB, $B { int f(const C *p) { return p->In::CB::m(); } }; int g() { C<int> c; return c.f(&c); }",
        ),
        (
            "temporary",
            "template <class T> struct C : IB, $B { int f() { return C().In::IB::m(); } }; int g() { return C<int>().f(); }",
        ),
        (
            "not_instantiated",
            "template <class T> struct C : IB, $B { int f() { return this->In::IB::m(); } };",
        ),
        (
            "nested",
            "template <class T> struct C { struct N : IB, $B { int f() { return this->In::IB::m(); } }; }; int g() { return C<int>::N().f(); }",
        ),
        (
            "local",
            "template <class T> int g() { struct L : IB, $B { int f() { return this->In::IB::m(); } } l; return l.f(); } int h() { return g<int>(); }",
        ),
    ] {
        for base in ["HasAcme", "None"] {
            let src = first_names(&body.replace("$B", base));
            each_mode(&format!("object_lookup_current_{label}_{base}"), &src, |fe, what| {
                let row = component(fe, 8, "In");
                assert!(fe.ast.written_refs.object_site(row).is_none(), "{what}");
                let got = respelled(fe, "In", 1, &["acme", "In"], false);
                // With `HasAcme` the scope of the class finds the name too.
                assert_eq!(got.is_ok(), base == "None", "{what}: {got:?}");
                let (query, owner) = &answers(fe, row)[0];
                assert!(owner.is_ok(), "{what}, {query}: {owner:?}");
            });
        }
    }
}

/// Another specialization of the class around the access is no current
/// instantiation, one written out (`C<T>`) or deduced (`auto`) is an object of
/// dependent type like any other, and a dependent base of the class or of one
/// around it can have the new name.
#[test]
fn objects_beside_the_current_instantiation_refuse() {
    use RequalReason as R;
    for (label, body, want) in [
        (
            "other_specialization",
            "template <class T> struct C : IB { int f(C<T *> *q) { return q->In::IB::m(); } }; int g() { C<int> c; C<int *> q; return c.f(&q); }",
            R::DependentMemberQualifier,
        ),
        (
            "written_out",
            "template <class T> struct C : IB, None { int f(C<T> &r) { return r.In::IB::m(); } }; int g() { C<int> c; return c.f(c); }",
            R::DependentMemberQualifier,
        ),
        (
            "pointer_written_out",
            "template <class T> struct C : IB, None { int f(C<T> *p) { return p->In::IB::m(); } }; int g() { C<int> c; return c.f(&c); }",
            R::DependentMemberQualifier,
        ),
        (
            "auto_pointer",
            "template <class T> struct C : IB, None { int f() { auto p = this; return p->In::IB::m(); } }; int g() { return C<int>().f(); }",
            R::DependentMemberQualifier,
        ),
        (
            "auto_star",
            "template <class T> struct C : IB, None { int f() { auto *p = this; return p->In::IB::m(); } }; int g() { return C<int>().f(); }",
            R::DependentMemberQualifier,
        ),
        (
            "auto_reference",
            "template <class T> struct C : IB, None { int f() { auto &r = *this; return r.In::IB::m(); } }; int g() { return C<int>().f(); }",
            R::DependentMemberQualifier,
        ),
        (
            "enclosing_dependent_base",
            "template <class T> struct E : T { struct N : IB { int f() { return this->In::IB::m(); } }; }; int g() { return E<None>::N().f(); }",
            R::NoEvidence,
        ),
        (
            "base_with_a_dependent_base",
            "template <class T> struct G { struct Q : T {}; struct N : Q, IB { int f() { return this->In::IB::m(); } }; }; int g() { return G<None>::N().f(); }",
            R::NoEvidence,
        ),
    ] {
        each_mode(&format!("object_lookup_beside_{label}"), &first_names(body), |fe, what| {
            assert_eq!(respelled(fe, "In", 1, &["acme", "In"], false), Err(want), "{what}");
        });
    }
}

/// The class lookup stops 256 bases deep: what is behind it is not known.
#[test]
fn a_class_with_deeper_bases_than_the_search_is_no_evidence() {
    for (depth, want) in [(200, RequalReason::ObjectClassLookup), (300, RequalReason::NoEvidence)] {
        let src = first_names(&format!(
            "template <int N> struct Ch : Ch<N - 1> {{}}; template <> struct Ch<0> : HasAcme {{}}; struct Y : IB, Ch<{depth}> {{}} y; int f() {{ return y.In::IB::m(); }}"
        ));
        each_mode(&format!("object_lookup_deep_{depth}"), &src, |fe, what| {
            assert_eq!(respelled(fe, "In", 1, &["acme", "In"], false), Err(want), "{what}");
        });
    }
}

/// A member access with an error has a row and no expression, so nothing is
/// known of its object.
#[test]
fn an_access_with_an_error_is_no_evidence() {
    let src = first_names("Der y; int f() { return y.In::IB::none; }");
    each_mode_with(&["20"], &[], 1, "object_lookup_error", &src, |fe, what| {
        assert_eq!(
            respelled(fe, "In", 1, &["acme", "In"], false),
            Err(RequalReason::NoEvidence),
            "{what}"
        );
    });
}

/// A template-id as first name has a gap, which refuses the name as it is
/// written too, also on a class that no other specialization can change.
#[test]
fn a_template_id_on_a_closed_class_is_refused() {
    for name in ["X<int>", "template X<int>"] {
        let src = format!(
            "\
namespace legacy {{ template <class> struct X {{ int m() {{ return 1; }} }}; }}
using legacy::X;
template <class T> int f() {{ struct L : X<int> {{}} l; return l.{name}::m(); }}
int main() {{ return f<int>(); }}
"
        );
        let label = format!("object_lookup_closed_template_id_{}", name.len());
        each_mode(&label, &src, |fe, what| {
            let row = component(fe, 3, "X");
            assert_refused(fe, row, RequalReason::ObjectClassLookup, what);
        });
    }
}

/// Programs `edit` of which moves a call: respelling the first name of the
/// qualifier, or dropping the `::` before it, makes a specialization look a
/// name up in the object's class that the written one did not. The runs of
/// the edited programs are in the comments (before -> after).
fn first_names(body: &str) -> String {
    format!(
        "\
namespace acme {{ namespace In {{ struct IB {{ int m() {{ return 1; }} }}; }} }}
namespace In = acme::In; using acme::In::IB;
struct OB {{ int m() {{ return 2; }} }};
struct HasIn : OB {{ struct In {{ typedef OB IB; }}; }};
struct HasAcme : OB {{ struct acme {{ struct In {{ typedef OB IB; }}; }}; }};
struct None {{}};
struct Der : acme::In::IB {{}}; struct DerIn : acme::In::IB, HasIn {{}};
{body}
"
    )
}

/// The answers for component `text` of line 8 with its first `replaced`
/// components, itself included, replaced by `path`.
fn respelled(
    fe: &FrontEnd<'_, '_>,
    text: &str,
    replaced: u8,
    path: &[&str],
    rooted: bool,
) -> Result<(), RequalReason> {
    let ast = fe.ast;
    let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
    let row = component(fe, 8, text);
    let entity = ast.written_refs.get(row).entity.unwrap();
    let target = NsRef::Real(ast.resolve_alias(entity));
    let path: Vec<_> = path.iter().map(|p| ast.symbols().intern(p)).collect();
    respell_admissible_written(&session, row, replaced, target, &path, rooted)
}

/// An edit that makes the object's class be asked for another first name is
/// refused if the class has that name, and answered where it has not. The
/// classes are local ones without a dependent base; for one that another
/// specialization can change, dropping the `::` is refused whatever the rows
/// say.
#[test]
fn a_new_first_name_is_looked_up_in_the_rows() {
    use RequalReason::{DependentMemberQualifier, NoEvidence, ObjectClassLookup};
    type Edit<'a> = (&'a str, u8, &'a [&'a str], bool);
    let ok: Result<(), RequalReason> = Ok(());
    let program = |class: &str, object: &str, calls: &str| {
        first_names(&format!(
            "template <class T> int f(T) {{ struct L : {class} {{}} l; return l.{object}::IB::m(); }}
int main() {{ return {calls}; }}"
        ))
    };
    let new = "acme::In::IB, HasAcme";
    let old = "acme::In::IB, HasIn";
    let none = "acme::In::IB, None";
    let member = first_names(
        "template <class T> struct S { struct L : acme::In::IB {}; int f() { L l; return l.::acme::In::IB::m(); } };
int main() { return S<char>().f(); }",
    );
    let object = first_names(
        "template <class T> int g(T t) { return t.::acme::In::IB::m(); }
int main() { return g(Der()); }",
    );
    let to_acme: Edit<'_> = ("In", 1, &["acme", "In"], false);
    let unroot: Edit<'_> = ("In", 2, &["acme", "In"], false);
    let hides = Err(ObjectClassLookup);
    let open = Err(DependentMemberQualifier);
    let cases = [
        // `In::` to `acme::In::`: clang 1 -> 2.
        ("prefix", program(new, "In", "f(0)"), to_acme, hides),
        ("prefix_none", program(none, "In", "f(0)"), to_acme, ok),
        ("prefix_rooted", program(new, "In", "f(0)"), ("In", 1, &["acme", "In"], true), ok),
        ("prefix_unused", program(none, "In", "0"), to_acme, Err(NoEvidence)),
        // `acme::In::` to `In::`: clang 1 -> 2.
        ("drop", program(old, "acme::In", "f(0)"), ("In", 2, &["In"], false), hides),
        // `::acme::In::` to `acme::In::`: clang 1 -> 2.
        ("root", program(new, "::acme::In", "f(0)"), unroot, hides),
        ("root_none", program(none, "::acme::In", "f(0)"), unroot, ok),
        ("root_unused", program(none, "::acme::In", "0"), unroot, Err(NoEvidence)),
        ("root_kept", program(new, "::acme::In", "f(0)"), ("In", 2, &["acme", "In"], true), ok),
        ("root_base", program("T, acme::In::IB", "::acme::In", "f(None())"), unroot, open),
        ("root_member", member, unroot, open),
        ("root_object", object, unroot, open),
    ];
    for (name, src, (text, replaced, path, rooted), want) in &cases {
        each_mode(&format!("object_lookup_first_{name}"), src, |fe, what| {
            assert_eq!(respelled(fe, text, *replaced, path, *rooted), *want, "{what}");
        });
    }
}

/// The respelling of the first name on an object of a local class that no
/// instantiation of this unit forms: no row is `NoEvidence`, because only a
/// row says of which class the object is. Behind `::` the class is not asked.
#[test]
fn a_new_first_name_without_a_row_is_no_evidence() {
    let src = first_names(
        "template <class T> int f(T) { struct L : acme::In::IB {} l; return l.In::IB::m(); }
int main() { return 0; }",
    );
    each_mode("object_lookup_no_row", &src, |fe, what| {
        let site = fe.ast.written_refs.object_site(component(fe, 8, "In")).unwrap();
        assert!(site.rows().is_empty() && site.gaps().is_empty(), "{what}");
        let edit = |rooted| respelled(fe, "In", 1, &["acme", "In"], rooted);
        assert_eq!(edit(false), Err(RequalReason::NoEvidence), "{what}");
        assert_eq!(edit(true), Ok(()), "{what}");
    });
}

/// A new first name that the object's class has is refused also where it is
/// the entity the edit means: `l.::v1::IB::m()` to `l.IB::m()` finds the
/// injected-class-name of the same `IB`, and the call stays. The answer is
/// stricter than it has to be.
#[test]
fn a_new_first_name_of_the_same_entity_is_refused() {
    let src = "\
inline namespace v1 { struct IB { int m() { return 1; } }; }
template <class T> int f(T) { struct L : IB {} l; return l.::v1::IB::m(); }
int main() { return f(0); }
";
    each_mode("object_lookup_first_same", src, |fe, what| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let row = component(fe, 2, "IB");
        let tu = NsRef::Real(fe.ast.tu);
        let answer = |rooted| respell_admissible(&session, row, 1, tu, rooted);
        assert_eq!(answer(true), Ok(vec![]), "{what}");
        assert_eq!(answer(false), Err(RequalReason::ObjectClassLookup), "{what}");
    });
}

/// The rename of `legacy` to `acme` in a qualifier whose object is of a class
/// that another specialization can change: a dependent type, a class with a
/// dependent base in any place, a member class that can be explicitly
/// specialized. Refused with and without a leading `::`, whatever this unit
/// instantiates: clang 19 and 22 call the other `m` for the new spelling
/// without `::` if the class behind `T` (or the specialization) has an
/// `acme`, and for the written one if it has a `legacy`. An ordinary class
/// and a local class without a dependent base keep their answers.
#[test]
fn an_open_class_refuses_every_spelling() {
    use RequalReason::{DependentMemberQualifier, NoEvidence};
    let open = [
        ("type", "template <class T> int f() { T l; return l.$Q::Base::m(); }"),
        ("local", "template <class T> int f() { struct L : T {} l; return l.$Q::Base::m(); }"),
        (
            "local_after",
            "template <class T> int f() { struct L : legacy::Base, T {} l; return l.$Q::Base::m(); }",
        ),
        (
            "local_before",
            "template <class T> int f() { struct L : T, legacy::Base {} l; return l.$Q::Base::m(); }",
        ),
        (
            "member",
            "template <class T> struct S { struct M : T {}; int g() { M l; return l.$Q::Base::m(); } }; \
             template <class T> int f() { return S<T>().g(); }",
        ),
        (
            "member_after",
            "template <class T> struct S { struct M : legacy::Base, T {}; int g() { M l; return l.$Q::Base::m(); } }; \
             template <class T> int f() { return S<T>().g(); }",
        ),
        (
            "member_no_base",
            "template <class T> struct S { struct M : legacy::Base {}; int g() { M l; return l.$Q::Base::m(); } }; \
             template <class T> int f() { return S<T>().g(); }",
        ),
        (
            "member_specialized",
            "template <class T> struct S { struct M : legacy::Base {}; int g() { M l; return l.$Q::Base::m(); } };
template <> struct S<New>::M : legacy::Base, Own { struct acme { using Base = Own; }; }; \
             template <class T> int f() { return S<T>().g(); }",
        ),
    ];
    let kept = [
        (
            "concrete",
            "struct L : legacy::Base, Own {}; template <class T> int f() { L l; return l.$Q::Base::m(); }",
        ),
        (
            "closed",
            "template <class T> int f() { struct L : legacy::Base {} l; return l.$Q::Base::m(); }",
        ),
    ];
    let forms = open.map(|f| (f, true)).into_iter().chain(kept.map(|f| (f, false)));
    for ((form, body), is_open) in forms {
        // `T` is the only base of `L : T`, so `New` and `Old` have `Base` too.
        let base = if matches!(form, "type" | "local" | "member") { "legacy::Base, " } else { "" };
        for (unit, calls) in [("new", "f<New>()"), ("old", "f<Old>()"), ("unused", "0")] {
            for spelling in ["legacy", "::legacy"] {
                let src = format!(
                    "\
namespace legacy {{ struct Base {{ int m() {{ return 1; }} }}; }}
struct Own {{ int m() {{ return 2; }} }};
struct New : {base}Own {{ struct acme {{ using Base = Own; }}; }};
struct Old : {base}Own {{ struct legacy {{ using Base = Own; }}; }};

{}
int main() {{ return {calls}; }}
",
                    body.replace("$Q", spelling)
                );
                let label = format!(
                    "object_lookup_open_{form}_{unit}_{}",
                    if spelling == "legacy" { "plain" } else { "rooted" }
                );
                each_mode(&label, &src, |fe, what| {
                    let ast = fe.ast;
                    let acme = ast.symbols().intern("acme");
                    let row = component(fe, 6, "legacy");
                    let entity = ast.written_refs.get(row).entity.unwrap();
                    let rename = [(entity, &[acme][..])];
                    let edited = NsCounterfactual { rename_ns: &rename, ..NsCounterfactual::NONE };
                    let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &edited);
                    for row in [row, component(fe, 6, "Base")] {
                        for rooted in [false, true] {
                            // Behind the written `::` nothing was looked up.
                            let refused = is_open && !(rooted && spelling == "::legacy");
                            // No row says whether the local class has `acme`.
                            let unknown = form == "closed" && unit == "unused" && !rooted;
                            let want = match (refused, unknown) {
                                (true, _) => Err(DependentMemberQualifier),
                                (_, true) => Err(NoEvidence),
                                _ => Ok(vec![acme]),
                            };
                            let got = respell_admissible_projected(&session, row, 1, rooted);
                            assert_eq!(got, want, "{what}, rooted {rooted}");
                        }
                        let owner = session.projected_ref_owner(row).map(|_| ());
                        let want = if is_open && spelling == "legacy" {
                            Err(DependentMemberQualifier)
                        } else {
                            Ok(())
                        };
                        assert_eq!(owner, want, "{what}, owner");
                    }
                });
            }
        }
    }
}

/// Respelling the first name on an object of an ordinary class, which has no
/// record: refused where the class, or a base, has the new name.
#[test]
fn a_new_first_name_on_an_ordinary_object() {
    use RequalReason::ObjectClassLookup;
    let ok: Result<(), RequalReason> = Ok(());
    let hides = Err(ObjectClassLookup);
    let objects = "\
struct X : acme::In::IB, HasAcme {}; struct Y : acme::In::IB {}; struct P { X *operator->(); }; \
struct U : acme::In::IB, HasAcme { int h(); }; X x, xs[1]; X &r = x; Y y; P p; X mk();";
    let line = |code: &str| format!("{objects} {code}");
    // The code (clang: 1 before, 2 after for the refused ones), and the
    // answers for `In::` or `::acme::In::` to `acme::In::`.
    let cases: [(&str, &str, Result<(), RequalReason>); 21] = [
        ("dot", "int f() { return x.In::IB::m(); }", hides),
        ("arrow", "int f() { return (&x)->In::IB::m(); }", hides),
        ("reference", "int f() { return r.In::IB::m(); }", hides),
        ("decayed", "int f() { return xs->In::IB::m(); }", hides),
        ("smart", "int f() { return p->In::IB::m(); }", hides),
        ("prvalue", "int f() { return mk().In::IB::m(); }", hides),
        ("comment", "int f() { return x. /* . */ In::IB::m(); }", hides),
        ("template", "template <class T> int f() { return x.In::IB::m(); }", hides),
        ("operand", "using Q = decltype(x.In::IB::m());", hides),
        ("dtor", "void f() { x.In::IB::~IB(); }", hides),
        // Refused before the class is asked: `acme` is hidden inside `U`.
        ("this", "int U::h() { return this->In::IB::m(); }", Err(RequalReason::NoEvidence)),
        ("rooted", "int f() { return x.::acme::In::IB::m(); }", hides),
        (
            "field",
            "namespace acme::In { struct FB { int d; }; } struct FX : acme::In::FB, HasAcme {}; FX fx; int f() { return fx.In::FB::d; }",
            hides,
        ),
        (
            "field_arrow",
            "namespace acme::In { struct FB { int d; }; } struct FX : acme::In::FB, HasAcme {}; FX fx; int f() { return (&fx)->In::FB::d; }",
            hides,
        ),
        (
            "static_field",
            "namespace acme::In { struct FB { static int s; }; } struct FX : acme::In::FB, HasAcme {}; FX fx; int f() { return fx.In::FB::s; }",
            hides,
        ),
        ("no_member", "int f() { return y.In::IB::m(); }", ok),
        ("dtor_no_member", "void f() { y.In::IB::~IB(); }", ok),
        (
            "pseudo_dtor",
            "namespace acme::In { using I = int; } void f(int *i) { i->In::I::~I(); }",
            ok,
        ),
        ("no_member_rooted", "int f() { return y.::acme::In::IB::m(); }", ok),
        ("no_access", "int f() { return sizeof(In::IB); }", ok),
        ("after_access", "int f() { return y.m() + sizeof(In::IB); }", ok),
    ];
    for (name, code, want) in &cases {
        each_mode(&format!("object_lookup_plain_{name}"), &first_names(&line(code)), |fe, what| {
            let replaced = if name.contains("rooted") { 2 } else { 1 };
            let edit = |rooted| respelled(fe, "In", replaced, &["acme", "In"], rooted);
            assert_eq!(edit(false), *want, "{what}");
            assert_eq!(edit(true), Ok(()), "{what}");
        });
    }
}

/// A destructor name with a dependent type is no part of the qualifier's
/// chain. It is found by the tokens behind the last component, whatever its
/// template arguments are; where a macro or a directive has them, nothing is
/// known of the access.
#[test]
fn a_dependent_destructor_name_behind_arguments() {
    let refused = ["Err(ObjectClassLookup)", "Ok(())"];
    let unknown = ["Err(NoEvidence)"; 2];
    let in_macro = ["Err(QualifierIsMacro"; 2];
    for (label, code, want) in [
        ("plain", "@.In::V<T>::~V();", refused),
        ("parameter", "@.In::IB::~T();", refused),
        ("alias", "@.In::IB::~Al<T>();", refused),
        ("alias_component", "@.In::Al<T>::~Al<T>();", refused),
        ("arrow", "(&@)->In::V<T>::~V();", refused),
        ("arguments", "(&@)->In::V<T, T, T, T, T>::~V<T, T, T, T, T>();", refused),
        ("nested", "(&@)->In::V<V<T>, V<V<T>>>::~V<V<T>, V<V<T>>>();", refused),
        ("destructor", "(&@)->In::V<T>::~V<decltype(@.C::~C()), T>();", refused),
        ("comment", "(&@)->In::V<T /* > */> :: /* c */ ~ V();", refused),
        ("digraph", "(&@)->In::V<decltype(T<%%>)>::~V();", refused),
        ("digraph_square", "(&@)->In::V<T<:3:>>::~V();", refused),
        ("splice", "(&@)->In::V<T>:\\\n:~V();", refused),
        ("greater", "(&@)->In::V<decltype((sizeof(T)>1))>::~V();", refused),
        ("lambda", "(&@)->In::V<decltype([]{ return 1 > 0; })>::~V();", refused),
        ("string", "(&@)->In::V<decltype(T(sizeof(\">::~V\")))>::~V();", refused),
        ("less", "(&@)->In::V<decltype(T(1)), N<sizeof(T)<1>>::~V();", unknown),
        ("macro_whole", "DTOR(@);", in_macro),
        ("macro_name", "(&@)->In::NAME<T>::~V();", in_macro),
        ("macro_tail", "(&@)->In::V<T> TAIL;", unknown),
        ("macro_tail_arguments", "(&@)->In::V<T> TAIL_T;", refused),
        ("macro_colons", "(&@)->In::V<T> COLONS ~V();", unknown),
        ("macro_destructor", "(&@)->In::V<T>::DESTRUCTOR;", unknown),
        ("macro_arguments", "(&@)->In::V ARGUMENTS::~V();", unknown),
        // The file's tokens show `V<...>()`, `V<...>::fn` or `V<...>,` there.
        ("macro_in_arguments_call", "(&@)->In::V<DTOR_THEN g<T>();", unknown),
        ("macro_in_arguments", "(&@)->In::V<DTOR_THEN_G>();", unknown),
        ("macro_in_arguments_name", "(&@)->In::V<DTOR_THEN_W>::fn();", unknown),
        ("macro_head", "HEAD(@)::~V();", unknown),
        ("macro_open", "(&@)->In::V<N_OPEN 1>, T>::~V();", unknown),
        ("macro_open_close", "(&@)->In::V<N_OPEN sizeof(T)>>::~V();", unknown),
        ("macro_close", "(&@)->In::V<T CLOSE::~V();", unknown),
        ("directive", "(&@)->In::V<T>\n#if 1\n::~V()\n#endif\n;", unknown),
        ("directive_arguments", "(&@)->In::V<\n#if 0\n>::x\n#endif\nT>::~V();", unknown),
    ] {
        for (object, want) in ["x", "y"].into_iter().zip(want) {
            let src = format!(
                "\
namespace acme {{ namespace In {{ template <class...> struct V {{}}; struct IB {{}}; template <int> struct N {{}}; template <class T> struct Id {{ using type = IB; }}; template <class T> using Al = typename Id<T>::type; }} }}
namespace In = acme::In; using acme::In::V; using acme::In::Al; using acme::In::N;
struct X : acme::In::IB, V<int> {{ struct acme {{}}; }} x; struct Y : acme::In::IB, V<int> {{}} y;
#define DTOR(o) (&o)->In::V<T, T, T>::~V<T, T, T>()
#define NAME V
#define TAIL ::~V()
#define TAIL_T ::~V<T>()
#define COLONS ::
#define DESTRUCTOR ~V()
#define ARGUMENTS <T>
#define DTOR_THEN T>::~V();
#define DTOR_THEN_G T>::~V(); g<T
#define DTOR_THEN_W T>::~V(); W<T
#define N_OPEN N<
#define CLOSE >
#define HEAD(o) (&o)->In::V<T>
template <class> void g(); template <class> struct W {{ static void fn(); }};
template <class T, class C> void f() {{
  {}
}}
",
                code.replace('@', object)
            );
            let label = format!("object_lookup_dependent_dtor_{label}_{object}");
            each_mode_of(&["20"], &label, &src, |fe, what| {
                let ast = fe.ast;
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let (row, entry) = ast
                    .written_refs
                    .iter()
                    .filter(|(_, r)| r.qualifier.link() == QualLink::None)
                    .filter(|(_, r)| r.role == RefRole::Nns)
                    .find(|(_, r)| {
                        let lo = fe.sm.spelling_loc(r.range.lo);
                        fe.sm.span_text(Span::new(lo, lo.with_offset(2))) == Some("In")
                    })
                    .unwrap();
                let target = NsRef::Real(ast.resolve_alias(entry.entity.unwrap()));
                let path = ["acme", "In"].map(|p| ast.symbols().intern(p));
                let got = respell_admissible_written(&session, row, 1, target, &path, false);
                let got = format!("{got:?}");
                assert!(got.starts_with(want), "{what}: {got}, not {want}");
            });
        }
    }
}

/// A chain that ends in its qualifier and is no member access, also in the
/// argument of a macro. WP-5560 records the name behind a reflection
/// qualifier, so a macro boundary at that name can now refuse the edit.
#[test]
fn a_qualifier_without_a_name_behind() {
    let macros = "#define ID(...) __VA_ARGS__\n#define NAME fn\n";
    for (label, code) in [
        ("member_pointer", "int In::IB::*p;"),
        ("member_function_pointer", "int (In::IB::*p)();"),
        ("type", "constexpr auto r = ^^In::IB;"),
        ("function", "constexpr auto r = ^^In::fn;"),
        ("template", "constexpr auto r = ^^In::V;"),
        ("concept", "constexpr auto r = ^^In::C;"),
    ] {
        let label = format!("object_lookup_no_name_{label}");
        // Two lines joined for each `#define`, so that `code` stays on line 8.
        let src = first_names(code).replacen('\n', " ", 2).replacen(
            "struct IB",
            "int fn(); template <class> struct V; template <class> concept C = true; struct IB",
            1,
        );
        let src = format!("{macros}{src}");
        each_mode_with(&["26"], &["-freflection"], 0, &label, &src, |fe, what| {
            assert_eq!(respelled(fe, "In", 1, &["acme", "In"], false), Ok(()), "{what}");
        });
    }
    // The whole operand can be kept inside a single macro argument.
    for (label, code) in [
        ("argument", "constexpr auto r = ID(^^In::fn);"),
        ("argument_end", "constexpr auto r = ^^ID(In)::fn;"),
        ("macro", "constexpr auto r = ^^In::NAME;"),
    ] {
        let label = format!("object_lookup_kept_{label}");
        let src = first_names(code).replacen('\n', " ", 2);
        let src = format!("{macros}{}", src.replacen("struct IB", "int fn(); struct IB", 1));
        each_mode_with(&["26"], &["-freflection"], 0, &label, &src, |fe, what| {
            let record = fe.pp.record().unwrap();
            let session = RequalSession::new(fe.ast, fe.sm, record, &NsCounterfactual::NONE);
            let row = component(fe, 8, "In");
            let kept = respell_admissible_projected(&session, row, 0, false);
            let expected = match label.as_str() {
                "object_lookup_kept_argument_end" => {
                    Err(RequalReason::QualifierIsMacro(fe.ast.symbols().intern("ID")))
                }
                "object_lookup_kept_macro" => Err(RequalReason::InsideMacroInvocation),
                _ => Ok(Vec::new()),
            };
            assert_eq!(kept, expected, "{what}");
            // What the macro has behind its parameter is not looked at, but
            // `^^` in front of it is part of no member access.
            if label == "object_lookup_kept_argument_end" {
                let entity = fe.ast.written_refs.get(row).entity.unwrap();
                let acme = fe.ast.decls.get(fe.ast.resolve_alias(entity)).ctx().unwrap();
                let got = requal_admissible(&session, row, NsRef::Real(acme), false);
                assert!(got.is_ok(), "{what}: {got:?}");
            }
        });
    }
}

/// `->` before a trailing return type and the `template` of an explicit
/// instantiation start no member access: the qualifier keeps its answer.
#[test]
fn an_arrow_or_template_without_an_object() {
    for (label, code) in [
        ("trailing", "auto f() -> In::IB;"),
        ("trailing_template", "template <class T> auto f(T) -> In::IB { return {}; }"),
        ("lambda", "auto l = []() -> In::IB { return {}; };"),
        ("guide", "template <class T> struct G { G(T); }; G(int) -> G<In::IB>;"),
        (
            "instantiation",
            "template <class T> In::IB f(T) { return {}; } template In::IB f<int>(int);",
        ),
    ] {
        let label = format!("object_lookup_no_object_{label}");
        each_mode(&label, &first_names(code), |fe, what| {
            assert_eq!(respelled(fe, "In", 1, &["acme", "In"], false), Ok(()), "{what}");
        });
    }
}

/// The `.` before the qualifier is not the token before it in the file: it
/// comes from a macro, or a macro that expands to nothing or a directive is
/// between them. In every context that evaluates or instantiates nothing the
/// access has its expression, whose class is asked.
#[test]
fn an_access_that_a_macro_hides() {
    let accesses = [
        ("object", "#define OBJ(x) x.", "OBJ($O) In::IB::m()"),
        ("empty", "#define NOTHING", "$O. NOTHING In::IB::m()"),
        ("directive", "", "$O\n#if 1\n.\n#endif\nIn::IB::m()"),
    ];
    let contexts = [
        ("plain", "int f() { return $E; }"),
        ("discarded", "int f() { if constexpr (false) { return $E; } return 0; }"),
        (
            "discarded_template",
            "template <class T> int f() { if constexpr (sizeof(T) == 0) { return $E; } else return 0; } int g() { return f<int>(); }",
        ),
        ("operand", "using Q = decltype($E);"),
        ("default_argument", "int f(int a = $E);"),
        ("template_default_argument", "template <class T> int f(T t, int a = $E);"),
        (
            "failed",
            "template <class T, class = decltype(T::none, $E)> int f(T); int f(...); int g() { return f(0); }",
        ),
        (
            "requires",
            "template <class T> concept C = requires(T t) { t.none(); $E; }; constexpr bool b = C<int>;",
        ),
    ];
    for (access, define, code) in accesses {
        for (context, body) in contexts {
            for (object, want) in [("x", Err(RequalReason::ObjectClassLookup)), ("y", Ok(()))] {
                let expr = code.replace("$O", object);
                let src = first_names(&format!(
                    "struct X : acme::In::IB, HasAcme {{}}; struct Y : acme::In::IB {{}}; X x; Y y;\n{define}\n{}",
                    body.replace("$E", &expr)
                ));
                let line = if access == "directive" { 14 } else { 10 };
                let label = format!("object_lookup_macro_{access}_{context}_{object}");
                each_mode_of(&["20", "23"], &label, &src, |fe, what| {
                    let ast = fe.ast;
                    let session = RequalSession::new(
                        ast,
                        fe.sm,
                        fe.pp.record().unwrap(),
                        &NsCounterfactual::NONE,
                    );
                    let row = component(fe, line, "In");
                    let target = ast.resolve_alias(ast.written_refs.get(row).entity.unwrap());
                    let path = ["acme", "In"].map(|p| ast.symbols().intern(p));
                    let target = NsRef::Real(target);
                    let got = respell_admissible_written(&session, row, 1, target, &path, false);
                    assert_eq!(got, want, "{what}");
                });
            }
        }
    }
}

/// The entry of the only component `text` written on `line` that a macro
/// delivers, or of the `n`th one.
fn delivered(fe: &FrontEnd<'_, '_>, text: &str, n: usize) -> WrittenRefId {
    let refs = fe.ast.written_refs.iter().filter(|(_, r)| {
        let lo = fe.sm.spelling_loc(r.range.lo);
        let hi = lo.with_offset(u32::try_from(text.len()).unwrap());
        !r.range.lo.is_file() && fe.sm.span_text(Span::new(lo, hi)) == Some(text)
    });
    refs.map(|(id, _)| id).nth(n).unwrap_or_else(|| panic!("{text} {n}"))
}

/// What the three queries that replace a component say for `row` with one
/// component replaced by `legacy`'s name after its rename to `new`.
fn renamed(
    fe: &FrontEnd<'_, '_>,
    row: WrittenRefId,
    new: &str,
) -> [Result<Vec<String>, RequalReason>; 3] {
    let ast = fe.ast;
    let intern = |name| ast.symbols().intern(name);
    let new = intern(new);
    let legacy = ast.lookup_local(ast.tu, DeclName::ident(intern("legacy"))).iter().next();
    let legacy = legacy.unwrap();
    let rename = [(legacy, &[new][..])];
    let edited = NsCounterfactual { rename_ns: &rename, ..NsCounterfactual::NONE };
    let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &edited);
    let target = NsRef::Real(legacy);
    let words = |path: Vec<Symbol>| {
        path.iter().map(|name| name.as_str(ast.symbols()).to_owned()).collect::<Vec<_>>()
    };
    [
        respell_admissible_projected(&session, row, 1, false).map(words),
        respell_admissible(&session, row, 1, target, false).map(words),
        respell_admissible_written(&session, row, 1, target, &[new], false)
            .map(|()| words(vec![new])),
    ]
}

/// The first name of a qualifier that a macro's argument or body has: the
/// object's class is asked as without the macro, so the answer is lost only
/// where the class has the new name. A pointer-to-member declarator has no
/// object. The unedited and the edited programs of the kept answers return
/// the same with g++ 13, 14, 16.1 and clang 19, 22; with `X` for `Y` the
/// edit makes clang call the other `m`.
#[test]
fn a_qualifier_that_a_macro_has() {
    use RequalReason::ObjectClassLookup;
    let macros = "\
#define ID(...) __VA_ARGS__
#define CALL(o) o.legacy::B::m()
#define NESTED(o) ID(o.legacy::B::m())
#define PM(n) int legacy::B::*n
#define PV(n) int legacy::V<int>::*n
#define PC(C, n) int C::*n
#define STAR *
";
    for (label, code, object) in [
        ("argument", "int f() { return ID(@.legacy::B::m()); }", true),
        ("argument_arrow", "int f() { return ID((&@)->legacy::B::m()); }", true),
        ("body", "int f() { return CALL(@); }", true),
        ("body_in_template", "template <class T> int f() { return CALL(@); }", true),
        ("nested", "int f() { return NESTED(@); }", true),
        ("body_in_argument", "int f() { return ID(CALL(@)); }", true),
        ("pointer_argument", "ID(int legacy::B::*p) = &legacy::B::d;", false),
        ("pointer_body", "PM(p) = &legacy::B::d;", false),
        ("pointer_body_arguments", "PV(p);", false),
        ("pointer_component", "PC(legacy::B, p) = &legacy::B::d;", false),
        ("pointer_parameter", "int f(PM(p));", false),
    ] {
        for (class, own) in [("x", true), ("y", false)] {
            let src = format!(
                "{macros}\
namespace legacy {{ struct B {{ int d; int m() {{ return 1; }} }}; template <class> struct V {{}}; }}
struct Own {{ struct acme {{ struct B {{ int m() {{ return 2; }} }}; }}; }};
struct X : legacy::B, Own, Own::acme::B {{}} x; struct Y : legacy::B {{}} y;
{}
",
                code.replace('@', class)
            );
            each_mode_of(
                &["20"],
                &format!("object_lookup_in_macro_{label}_{class}"),
                &src,
                |fe, what| {
                    let row = delivered(fe, "legacy", 0);
                    let want = |new: &str| {
                        if object && own && new == "acme" {
                            Err(ObjectClassLookup)
                        } else {
                            Ok(vec![new.to_owned()])
                        }
                    };
                    // As written, too: the first name stays.
                    for new in ["acme", "other", "legacy"] {
                        for answer in renamed(fe, row, new) {
                            assert_eq!(answer, want(new), "{what}, {new}");
                        }
                    }
                },
            );
        }
    }
    // Behind a macro in the file's text the qualifier is no member access.
    let src =
        format!("{macros}namespace legacy {{ struct B {{ int d; }}; }}\nint legacy::B::STAR p;\n");
    each_mode_of(&["20"], "object_lookup_in_macro_star", &src, |fe, what| {
        for answer in renamed(fe, component(fe, 9, "legacy"), "acme") {
            assert_eq!(answer, Ok(vec!["acme".to_owned()]), "{what}");
        }
    });
}

/// A macro's body is one text for all its expansions. The answer is lost if
/// the class of one object has the new name, and a refusal without a look at
/// the classes keeps its reason, whatever expansion it comes from.
#[test]
fn one_body_and_several_objects() {
    use RequalReason::{DependentMemberQualifier, ObjectClassLookup};
    let ok = Ok(vec!["acme".to_owned()]);
    for (label, calls, want, landings) in [
        ("none", "CALL(y) + CALL(y)", ok.clone(), vec![Ok(()), Ok(())]),
        (
            "second",
            "CALL(y) + CALL(x)",
            Err(ObjectClassLookup),
            vec![Ok(()), Err(ObjectClassLookup)],
        ),
        (
            "first",
            "CALL(x) + CALL(y)",
            Err(ObjectClassLookup),
            vec![Err(ObjectClassLookup), Ok(())],
        ),
        (
            "dependent",
            "CALL(x) + CALL(t)",
            Err(DependentMemberQualifier),
            vec![Err(ObjectClassLookup), Err(DependentMemberQualifier)],
        ),
    ] {
        let src = format!(
            "\
#define CALL(o) o.legacy::B::m()
namespace legacy {{ struct B {{ int m() {{ return 1; }} }}; }}
struct Own {{ struct acme {{}}; }};
struct X : legacy::B, Own {{}} x; struct Y : legacy::B {{}} y;
template <class T> int f(T t) {{ return {calls}; }}
"
        );
        each_mode_of(&["20"], &format!("object_lookup_bodies_{label}"), &src, |fe, what| {
            for n in [0, 1] {
                // A dependent object refuses its own row before the others.
                let answers = renamed(fe, delivered(fe, "legacy", n), "acme");
                assert_eq!(answers, [want.clone(), want.clone(), want.clone()], "{what}, {n}");
            }
            let ast = fe.ast;
            let names = ["legacy", "acme"].map(|name| ast.symbols().intern(name));
            let legacy = ast.lookup_local(ast.tu, DeclName::ident(names[0])).iter().next().unwrap();
            let rename = [(legacy, &names[1..])];
            let edited = NsCounterfactual { rename_ns: &rename, ..NsCounterfactual::NONE };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &edited);
            let row = delivered(fe, "legacy", 0);
            let certificate =
                placement_certificate(&session, row, 1, NsRef::Real(legacy), false).unwrap();
            let verdicts: Vec<_> = certificate.landings.iter().map(|l| l.verdict).collect();
            assert_eq!(verdicts, landings, "{what}");
            assert_eq!(certificate.admissible(), want.clone().map(|_| ()), "{what}");
        });
    }
}

/// A row that is refused without a look at the object's class keeps its
/// reason beside the class that has the new name.
#[test]
fn a_refusal_keeps_its_reason() {
    use RequalReason::NotNamespaceMember;
    for (label, call) in [("text", "x.legacy::B::m()"), ("macro", "ID(x.legacy::B::m())")] {
        let src = format!(
            "\
#define ID(...) __VA_ARGS__
namespace legacy {{ struct B {{ int m() {{ return 1; }} }}; }}
struct A {{ struct acme {{}}; }};
struct X : legacy::B, A {{}} x;
int f() {{ return {call}; }}
"
        );
        each_mode_of(&["20"], &format!("object_lookup_reason_{label}"), &src, |fe, what| {
            let member = fe.ast.written_refs.iter().find(|(_, r)| r.role == RefRole::Member);
            let [projected, target, written] = renamed(fe, member.unwrap().0, "acme");
            assert!(projected.is_err(), "{what}");
            assert_eq!(target, Err(NotNamespaceMember), "{what}");
            assert_eq!(written, Err(NotNamespaceMember), "{what}");
        });
    }
}

/// The text behind a qualifier in a macro's body does not say what is behind
/// it where the macro is used: the next line starts with `;`, the use goes on
/// with `::~T()`. The object's class has the new name, and only kiln takes the
/// program.
#[test]
fn a_destructor_name_behind_a_macro_body() {
    let src = "\
struct Own { struct V { ~V() {} }; };
namespace legacy { struct V : Own::V { ~V() {} }; }
struct A { typedef Own acme; };
struct X : legacy::V, A {};
#define HEAD(o) (o)->legacy::V
;
template <class T> void f() { X *p = new X; HEAD(p)::~T(); }
int main() { f<legacy::V>(); }
";
    each_mode_of(&["20"], "object_lookup_body_end", src, |fe, what| {
        for text in ["legacy", "V"] {
            let got = renamed(fe, delivered(fe, text, 0), "acme");
            assert_eq!(got, [const { Err(RequalReason::NoEvidence) }; 3], "{what}, {text}");
        }
    });
}

/// `this->AL::m()` and `c->AL::m()` in a class template with a dependent
/// base, in the forms whose definition a specialization reaches in another
/// way than a member of a primary template. The instantiation's base has a
/// member `AL` that would give 2, and the row says so; g++ 13, 14, 16.1, clang
/// 19, 22 and kiln call the definition's `m` (1). So the owner is the
/// definition's, and every query that allows an edit refuses.
#[test]
fn the_owner_in_three_forms_of_the_current_instantiation() {
    for (label, class, call) in [
        (
            "partial_specialization",
            "template <class T, class U> struct C {};
template <class T> struct C<T, int> : T, legacy::B { int f() { return this->AL::m(); } };",
            "C<H, int>().f()",
        ),
        (
            "member_class_template",
            "template <class U> struct O { template <class T> struct C : T, legacy::B {
  int f() { return this->AL::m(); } }; };",
            "O<int>::C<H>().f()",
        ),
        (
            "friend_function",
            "template <class T> struct C : T, legacy::B {
  friend int g(C *c) { return c->AL::m(); } };",
            "g(&c)",
        ),
    ] {
        let src = format!(
            "\
namespace legacy {{ struct B {{ int m() {{ return 1; }} }}; typedef B AL; }}
using legacy::AL;
struct Own {{ int m() {{ return 2; }} }}; struct H : Own {{ typedef Own AL; }};
{class}
{}int main() {{ return {call}; }}
",
            if label == "friend_function" { "C<H> c; " } else { "" }
        );
        each_mode(&format!("object_lookup_owner_{label}"), &src, |fe, what| {
            let row = component(fe, 5, "AL");
            let site = fe.ast.written_refs.object_site(row).unwrap();
            let outcomes: Vec<_> = site.rows().iter().map(|r| r.outcome.name()).collect();
            assert_eq!(outcomes, ["different"], "{what}");
            let answers = answers(fe, row);
            let ok = answers.iter().filter(|(_, answer)| answer.is_ok());
            let ok: Vec<_> = ok.map(|(query, _)| query.as_str()).collect();
            // `projected_respell_target` only names a namespace, as the owner does.
            assert_eq!(ok, ["owner", "target 0", "target 1"], "{what}: {answers:?}");
        });
    }
}

/// What the first name of the sites on line 8 is in each specialization:
/// `None` for the definition context's, else the entity (or the outcome) in
/// the object's class. Panics on a gap or on two rows of one key.
fn bindings(src: &str, label: &str) -> Vec<(String, Option<String>)> {
    let out = std::sync::Mutex::new(None);
    each_mode(label, src, |fe, what| {
        let ast = fe.ast;
        let names = kiln_ast::dump::AstNames::new(ast);
        let mut rows: Vec<(String, Option<String>)> = Vec::new();
        for (id, site) in ast.written_refs.object_sites() {
            assert!(site.gaps().is_empty(), "{what}");
            for (r, key) in site.rows().iter().zip(ast.object_lookup_keys(fe.sm, id)) {
                let found = r.entity.map_or(r.outcome.name().to_owned(), |d| names.decl_key(d));
                rows.push((key.unwrap().args, (!r.outcome.keeps_definition()).then_some(found)));
            }
        }
        rows.sort();
        assert!(rows.windows(2).all(|w| w[0].0 != w[1].0), "{what}: {rows:?}");
        let mut out = out.lock().unwrap();
        assert_eq!(*out.get_or_insert_with(|| rows.clone()), rows, "{what}");
    });
    out.into_inner().unwrap().unwrap()
}

/// The records of a program before and after an edit that makes the object's
/// class be asked for another name differ for exactly the specializations
/// whose call moves (clang: 1 -> 2 for `<int>`, 1 -> 1 for `<char>`), and a
/// specialization that is only named (`<long>`) has a row in neither.
#[test]
fn an_edit_that_moves_a_call_changes_its_row() {
    let program = |of: &str, qualifier: &str| {
        first_names(&format!(
            "template <class T> struct S {{ struct L : acme::In::IB {{}}; int f() {{ L l; return l.{qualifier}::m(); }} }};
template <> struct S<int>::L : acme::In::IB, {of};
typedef S<long> Named; Named *named;
int main() {{ return S<char>().f() + S<int>().f(); }}"
        ))
    };
    let row = |args: &str, found: Option<&str>| (args.to_owned(), found.map(str::to_owned));
    let kept = [row("<char>", None), row("<int>", None)];
    for (label, of, before, after, found) in [
        ("root", "HasAcme {}", "::acme::In::IB", "acme::In::IB", "HasAcme::acme"),
        ("name", "HasAcme {}", "In::IB", "acme::In::IB", "HasAcme::acme"),
        // Here the class of every specialization has the name (the
        // injected-class-name `IB`), and it is the definition's.
        ("type", "OB { typedef OB IB; }", "::IB", "IB", "OB"),
    ] {
        let label = format!("object_lookup_edit_{label}");
        assert_eq!(bindings(&program(of, before), &format!("{label}_before")), kept);
        assert_eq!(
            bindings(&program(of, after), &format!("{label}_after")),
            [row("<char>", None), row("<int>", Some(found))],
            "{label}"
        );
    }
}

/// The key of a row is the same in two units that read the header at
/// another place, after other includes, and instantiate in another order. A
/// closure, a class of an unnamed namespace and an unnamed class have no
/// name another unit could not have for something else, so their rows have
/// no key.
#[test]
fn keys_do_not_depend_on_the_unit() {
    let dir = scratch("object_lookup_keys");
    let header = "\
#pragma once
namespace legacy { struct B { int m() { return 4; } }; }
namespace v { inline namespace v1 { template <class T, int N> struct Tag {}; } }
struct S1 {}; struct S2 {};
template <class U> struct Out {
  template <class T> int f(T) { struct L : T, legacy::B {} l; return l.legacy::B::m(); }
};
template <class T> int g(T) { struct L : T, legacy::B {} l; return l.legacy::B::m(); }
";
    std::fs::write(dir.join("h.h"), header).unwrap();
    std::fs::write(
        dir.join("other.h"),
        "#pragma once\nnamespace w { struct Tag {}; int before; }\n",
    )
    .unwrap();
    let a = "\
#include \"other.h\"
#include \"h.h\"
int a() { return g(S1{}) + g(v::Tag<int, 3>{}) + Out<char>{}.f(S2{}) + Out<w::Tag>{}.f(S1{}); }
";
    let b = "\
#include \"h.h\"
namespace v { struct Later {}; }
#include \"other.h\"
int b() { return Out<w::Tag>{}.f(S1{}) + Out<char>{}.f(S2{}) + g(v::v1::Tag<int, 3>{}) + g(S1{}); }
";
    let c = "\
#include \"h.h\"
namespace { struct Mine {}; }
static struct {} unnamed;
inline int c() { struct Local {}; return g([] {}) + g(Mine{}) + g(unnamed) + g(Local{}); }
int d() { return c(); }
";
    let keys = |file: &str, text: &str, level: &str| {
        std::fs::write(dir.join(file), text).unwrap();
        let args = [
            "-std=c++20".to_owned(),
            TARGET.to_owned(),
            level.to_owned(),
            "-fsyntax-only".to_owned(),
            dir.join(file).to_str().unwrap().to_owned(),
        ];
        let mut opts = FrontEndOptions::default();
        opts.written_refs = true;
        let out = std::sync::Mutex::new((Vec::new(), 0));
        let report = run_front_end("kiln++", &args, opts, |fe| {
            let mut out = out.lock().unwrap();
            for (id, _) in fe.ast.written_refs.object_sites() {
                for key in fe.ast.object_lookup_keys(fe.sm, id) {
                    match key {
                        Some(k) => out.0.push((k.file, k.offset, k.args)),
                        None => out.1 += 1,
                    }
                }
            }
            out.0.sort();
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{file}: {:?}", report.first_error);
        out.into_inner().unwrap()
    };
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        let (first, none) = keys("a.cpp", a, level);
        assert_eq!(none, 0, "{level}: {first:?}");
        assert_eq!(first, keys("b.cpp", b, level).0, "{level}");
        let member = header.find("legacy::B::m").unwrap() as u32;
        let free = header.rfind("legacy::B::m").unwrap() as u32;
        let got: Vec<(u32, &str)> = first.iter().map(|k| (k.1, k.2.as_str())).collect();
        assert_eq!(
            got,
            [
                (member, "<char><S2>"),
                (member, "<w::Tag><S1>"),
                (free, "<S1>"),
                (free, "<v::v1::Tag<int, 3>>"),
            ],
            "{level}"
        );
        assert!(first.iter().all(|k| k.0.ends_with("h.h")), "{first:?}");
        let (named, none) = keys("c.cpp", c, level);
        assert_eq!((named.len(), none), (1, 3), "{level}: {named:?}");
    }
}

/// Runs kiln++ in `dir` and returns its output.
fn kiln(dir: &std::path::Path, args: &[&str]) -> (String, String) {
    let bin = std::path::Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let out = std::process::Command::new(bin).current_dir(dir).args(args).output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    assert!(out.status.success(), "kiln++ {args:?}: {}", text(&out.stderr));
    (text(&out.stdout), text(&out.stderr))
}

/// The text, a PCH, a replayed module unit and a module's declaration image
/// give the same records, for the instantiations in the header and for those
/// the unit that reads it adds.
#[test]
fn carried_like_the_text() {
    let dir = scratch("object_lookup_carried");
    let body = "\
namespace legacy { struct B { int m() { return 4; } }; }
struct OB { int m() { return 50; } };
struct None {};
struct Other : OB { struct legacy { typedef OB B; }; };
template <class T> int g(T) { struct L : T, legacy::B {} l; return l.legacy::B::m(); }
template <class T> struct A { struct K : legacy::B {}; int f() { K k; return k.legacy::B::m(); } };
template <class T> int d(T t) { return t.legacy::B::m(); }
template <class T> void z(T *t) { t->legacy::B::~B(); }
template <class T> int arr() { T a[1]; return a->legacy::B::m(); }
inline int here() { legacy::B b; z(&b); return g(None{}) + A<int>{}.f() + arr<legacy::B>(); }
";
    let use_of = "int use() { return g(Other{}) + here(); }\n";
    std::fs::write(dir.join("h.h"), body).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m; export {{\n{body}}}\n")).unwrap();
    std::fs::write(dir.join("text.cpp"), format!("#include \"h.h\"\n{use_of}")).unwrap();
    std::fs::write(dir.join("use.cpp"), use_of).unwrap();
    std::fs::write(dir.join("imp.cpp"), format!("import m;\n{use_of}")).unwrap();
    let fields = |out: &str| -> Vec<String> {
        out.lines()
            .filter_map(|l| l.split_once(" obj-lookup=").map(|(_, f)| f.to_owned()))
            .collect()
    };
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        let base = ["-std=c++20", TARGET, level, "-fkiln-written-refs"];
        let run = |args: &[&str]| kiln(&dir, &[&base[..], args].concat());
        let read = |args: &[&str], used: &str| {
            let dump = ["-fsyntax-only", "-fkiln-dump-written-refs", "-v"];
            let (out, err) = run(&[&dump[..], args].concat());
            assert!(err.contains(used), "{level} {args:?}: {err}");
            fields(&out)
        };
        let text = read(&["text.cpp"], "");
        assert_eq!(
            text,
            [
                "templated-class,base=yes,name:{<None>}=not-found;\
                 {<Other>}=different(Other::legacy)",
                "templated-class,base=no,name,replaceable:{<int>}=not-found",
                "dependent-object,base=unknown,name,replaceable:{<legacy::B>}=not-found",
                "dependent-object,base=unknown,name,replaceable:incomplete(not-known)",
            ],
            "{level}"
        );
        run(&["-x", "c++-header", "h.h", "-o", "h.pch"]);
        assert_eq!(read(&["-include-pch", "h.pch", "use.cpp"], "snapshot"), text, "{level} PCH");
        run(&["--precompile", "m.cppm", "-o", "m.pcm"]);
        let at_import = ["-fmodule-file=m=m.pcm", "imp.cpp"];
        assert_eq!(read(&at_import, ""), text, "{level} replayed");
        run(&["-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
        let image = read(
            &[&["-fkiln-bmi-image"][..], &at_import].concat(),
            "imported 'm' from its declaration image",
        );
        assert_eq!(image, text, "{level} image");
    }
}
