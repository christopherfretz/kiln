//! What an instantiation finds in the object's class for the first name of
//! a member-access qualifier, and the requalification answers it takes back
//! (spec/ast.md §18.16.10, WP-5770).

#![forbid(unsafe_code)]

mod scratch;

use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_ast::written_refs::{QualLink, RefRole, WrittenRefId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    RequalReason, RequalSession, projected_respell_target, requal_admissible, respell_admissible,
    respell_admissible_projected, respell_admissible_written,
};
use scratch::scratch;

const TARGET: &str = "--target=x86_64-unknown-linux-gnu";

/// Parses `src` at both compatibility levels, in C++17, 20 and 23.
fn each_mode(label: &str, src: &str, check: impl Fn(&FrontEnd<'_, '_>, &str) + Sync) {
    let dir = scratch(label);
    let main = dir.join("t.cpp");
    std::fs::write(&main, src).unwrap();
    for level in ["19", "22"] {
        for std in ["17", "20", "23"] {
            let what = format!("{label}, level {level}, C++{std}");
            let args = [
                format!("-std=c++{std}"),
                TARGET.to_owned(),
                format!("-fclang-compat={level}"),
                "-fsyntax-only".to_owned(),
                main.to_str().unwrap().to_owned(),
            ];
            let mut opts = FrontEndOptions::default();
            opts.written_refs = true;
            opts.pp_record = true;
            opts.written_ref_keys = true;
            opts.decl_extents = true;
            opts.pp_record_scope = kiln_pp::PpRecordScope::Full;
            opts.token_table = true;
            opts.record_lookups = true;
            let report = run_front_end("kiln++", &args, opts, |fe| check(fe, &what)).unwrap();
            assert_eq!(report.errors, 0, "{what}: {:?}", report.first_error);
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
        assert_refused(fe, component(fe, 3, "AL"), RequalReason::ObjectClassLookup, what);
    });
}

/// Every outcome on an object of dependent type (`d`) and of a local class
/// (`l`): the class has no such name, the same entity, another one (a class,
/// a typedef, a type that is no class), and two bases that disagree.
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
    expect(
        "object_lookup_outcomes",
        OUTCOMES,
        &[
            "13 legacy: <None>=not-found; <Other>=different(Other::legacy)",
            "14 Base: <NoScope>=different(NoScope::Base); <None>=not-found; \
             <SameBase>=same(legacy::B); <Two>=ambiguous",
            "15 legacy: <Derived>=not-found",
        ],
    );
}

/// A class without a dependent base: a member class that an explicit
/// specialization replaces, and one that nothing replaces. The query refuses
/// the first and keeps its answer for the second and for a site nothing
/// instantiates.
const MEMBER_CLASS: &str = "\
namespace legacy { struct B { int m() { return 4; } }; }
struct OB { int m() { return 50; } };
template <class T> struct A { struct K : legacy::B {}; int f() { K k; return k.legacy::B::m(); } };
template <> struct A<int>::K : legacy::B { struct legacy : OB { typedef OB B; }; };
template <class T> struct C { struct K : legacy::B {}; int f() { K k; return k.legacy::B::m(); } };
template <class T> struct D { struct K : legacy::B {}; int f() { K k; return k.legacy::B::m(); } };
int main() { return A<int>{}.f() + A<char>{}.f() + C<int>{}.f(); }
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
        ],
    );
    each_mode("object_lookup_member_class_query", MEMBER_CLASS, |fe, what| {
        assert_refused(fe, component(fe, 3, "legacy"), RequalReason::ObjectClassLookup, what);
        for line in [5, 6] {
            let got = answers(fe, component(fe, line, "legacy"));
            assert!(got.iter().any(|(_, a)| a.is_ok()), "{what}, line {line}: {got:?}");
        }
    });
}

/// What the record does not cover: `operator->`, a template-id as first
/// component, a destructor name. Each instantiated site says so, and the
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

/// The current instantiation: every compiler keeps the definition's name,
/// so `this->` rows keep the answers they had.
#[test]
fn the_current_instantiation_keeps_its_answer() {
    let src = "\
namespace legacy { struct B { int m() { return 4; } }; }
struct OB { int m() { return 50; } };
struct Other : OB { struct legacy { typedef OB B; }; };
template <class T> struct D : T, legacy::B { int f() { return this->legacy::B::m(); } };
int main() { return D<Other>{}.f(); }
";
    each_mode("object_lookup_this", src, |fe, what| {
        let id = component(fe, 4, "legacy");
        assert!(fe.ast.written_refs.object_site(id).is_some(), "{what}");
        assert!(!answers(fe, id).iter().any(|(_, a)| *a == Err(RequalReason::ObjectClassLookup)));
    });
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
/// refused if one specialization's class has that name, and answered where
/// none has it.
#[test]
fn a_new_first_name_is_looked_up_in_the_rows() {
    use RequalReason::{NoEvidence, ObjectClassLookup};
    let member = |of: &str, object: &str, calls: &str| {
        first_names(&format!(
            "template <class T> struct S {{ struct L : acme::In::IB {{}}; int f() {{ L l; return l.{object}::IB::m(); }} }};
template <> struct S<int>::L : acme::In::IB, {of} {{}};
int main() {{ return {calls}; }}"
        ))
    };
    let local = |object: &str, calls: &str| {
        first_names(&format!(
            "template <class T> int f(T) {{ struct L : T, acme::In::IB {{}} l; return l.{object}::IB::m(); }}
int main() {{ return {calls}; }}"
        ))
    };
    let object = |object: &str, calls: &str| {
        first_names(&format!(
            "template <class T> int g(T t) {{ return t.{object}::IB::m(); }}
int main() {{ return {calls}; }}"
        ))
    };
    let both = "S<char>().f() + S<int>().f()";
    type Edit<'a> = (&'a str, u8, &'a [&'a str], bool);
    let cases: [(&str, String, Edit<'_>, Result<(), RequalReason>); 12] = [
        // `In::` -> `acme::In::`: clang 1 -> 2 for S<int>.
        (
            "prefix",
            member("HasAcme", "In", both),
            ("In", 1, &["acme", "In"], false),
            Err(ObjectClassLookup),
        ),
        ("prefix_none", member("None", "In", both), ("In", 1, &["acme", "In"], false), Ok(())),
        ("prefix_rooted", member("HasAcme", "In", both), ("In", 1, &["acme", "In"], true), Ok(())),
        (
            "prefix_unused",
            member("HasAcme", "In", "0"),
            ("In", 1, &["acme", "In"], false),
            Err(NoEvidence),
        ),
        // `acme::In::` -> `In::`: clang 1 -> 2 for S<int>.
        (
            "drop",
            member("HasIn", "acme::In", both),
            ("In", 2, &["In"], false),
            Err(ObjectClassLookup),
        ),
        // `::acme::In::` -> `acme::In::`, a member class.
        (
            "root",
            member("HasAcme", "::acme::In", both),
            ("In", 2, &["acme", "In"], false),
            Err(ObjectClassLookup),
        ),
        (
            "root_none",
            member("None", "::acme::In", both),
            ("In", 2, &["acme", "In"], false),
            Ok(()),
        ),
        (
            "root_kept",
            member("HasAcme", "::acme::In", both),
            ("In", 2, &["acme", "In"], true),
            Ok(()),
        ),
        // The new name comes from the dependent base only.
        (
            "base",
            local("::acme::In", "f(None()) + f(HasAcme())"),
            ("In", 2, &["acme", "In"], false),
            Err(ObjectClassLookup),
        ),
        ("base_none", local("::acme::In", "f(None())"), ("In", 2, &["acme", "In"], false), Ok(())),
        // An object of dependent type: clang and kiln 1 -> 2.
        (
            "object",
            object("::acme::In", "g(Der()) + g(DerIn())"),
            ("In", 2, &["In"], false),
            Err(ObjectClassLookup),
        ),
        ("object_none", object("::acme::In", "g(Der())"), ("In", 2, &["In"], false), Ok(())),
    ];
    for (name, src, (text, replaced, path, rooted), want) in &cases {
        each_mode(&format!("object_lookup_first_{name}"), src, |fe, what| {
            assert_eq!(respelled(fe, text, *replaced, path, *rooted), *want, "{what}");
        });
    }
}

/// A new first name that the object's class has is refused also where it is
/// the entity the edit means: `l.::v1::IB::m()` to `l.IB::m()` finds the
/// injected-class-name of the same `IB`, and the call stays. The answer is
/// stricter than it has to be.
#[test]
fn a_new_first_name_of_the_same_entity_is_refused() {
    let src = "\
inline namespace v1 { struct IB { int m() { return 1; } }; }
template <class T> struct S { struct L : IB {}; int f() { L l; return l.::v1::IB::m(); } };
int main() { return S<char>().f(); }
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

/// An object whose class is known only in a specialization (a local class or a
/// member class with a dependent base, a type-dependent object): the edit
/// `legacy::Base` or `::acme::Base` to `acme::Base` is refused where one
/// specialization's class has its own `acme` (clang: 1 -> 2), and where the
/// unit instantiates nothing.
#[test]
fn a_new_first_name_in_an_open_class() {
    use RequalReason::{DependentMemberQualifier, NoEvidence, ObjectClassLookup};
    let program = |form: &str, qualifier: &str, calls: &str| {
        let body = form.replace("$Q", qualifier);
        format!(
            "\
namespace acme {{ struct Base {{ int m() {{ return 1; }} }}; }}
namespace legacy {{ using ::acme::Base; }}
struct Own {{ int m() {{ return 2; }} }};
struct D : acme::Base, Own {{ struct acme {{ using Base = Own; }}; }};
struct E : acme::Base {{}};
template <class T> int none(T) {{ return 0; }}

{body}
int main() {{ return {calls}; }}
"
        )
    };
    let forms = [
        ("local", "template <class T> int f(T) { struct L : T {} l; return l.$Q::Base::m(); }"),
        (
            "member",
            "template <class T> struct S { struct L : T {}; int g() { L l; return l.$Q::Base::m(); } }; \
             template <class T> int f(T) { return S<T>().g(); }",
        ),
        ("object", "template <class T> int f(T t) { return t.$Q::Base::m(); }"),
    ];
    for (form, body) in forms {
        for (unit, calls, rooted) in
            [("has", "f(E()) + f(D())", ObjectClassLookup), ("unused", "none(E())", NoEvidence)]
        {
            for (spelling, name, want) in
                [("legacy", "legacy", DependentMemberQualifier), ("::acme", "acme", rooted)]
            {
                let label = format!("object_lookup_open_{form}_{unit}_{name}");
                each_mode(&label, &program(body, spelling, calls), |fe, what| {
                    let ast = fe.ast;
                    let session = RequalSession::new(
                        ast,
                        fe.sm,
                        fe.pp.record().unwrap(),
                        &NsCounterfactual::NONE,
                    );
                    let row = component(fe, 8, name);
                    let acme = ast.symbols().intern("acme");
                    let target = ast.written_refs.iter().find_map(|(_, r)| {
                        let text = fe.sm.span_text(r.range);
                        (r.role == RefRole::Nns && text == Some("acme")).then_some(r.entity?)
                    });
                    let target = NsRef::Real(target.unwrap());
                    let got = respell_admissible_written(&session, row, 1, target, &[acme], false);
                    assert_eq!(got, Err(want), "{what}");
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
    let cases: [(&str, &str, Result<(), RequalReason>); 18] = [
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
inline int here() { legacy::B b; z(&b); return g(None{}) + A<int>{}.f(); }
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
