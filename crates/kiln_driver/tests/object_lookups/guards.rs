//! Qualifiers across macro boundaries and precedence of existing refusals.

use kiln_ast::written_refs::{ObjectLookupGaps, ObjectLookupOutcome};
use kiln_driver::{
    LandingReason, respell_stringized_argument_admissible, stringized_argument_certificate,
};

use super::{
    FrontEnd, NsCounterfactual, NsRef, RequalReason as R, RequalSession, component, delivered,
    each_mode_of, placement_certificate, renamed, respell_admissible, respell_admissible_projected,
};

fn legacy_namespace(fe: &FrontEnd<'_, '_>) -> kiln_ast::DeclId {
    fe.ast
        .lookup_local(fe.ast.tu, super::DeclName::ident(fe.ast.symbols().intern("legacy")))
        .iter()
        .next()
        .unwrap()
}

#[test]
fn closed_local_destructor_has_a_gap_even_with_a_known_base() {
    let src = "#define HEAD(o) o.legacy::B
namespace legacy { struct B { ~B() {} }; }
template <class T> void f() { struct L : legacy::B {}; L *p = new L; HEAD((*p))::~B(); }
int main() { f<int>(); }";
    each_mode_of(&["20"], "dtor_head", src, |fe, what| {
        let row = delivered(fe, "legacy", 0);
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let legacy = legacy_namespace(fe);
        assert_eq!(session.projected_ref_owner(row).err(), Some(R::ObjectClassLookup), "{what}");
        for (count, target) in [(0, fe.ast.tu), (1, legacy)] {
            let target = NsRef::Real(target);
            let want = Some(R::ObjectClassLookup);
            assert_eq!(
                respell_admissible(&session, row, count, target, false).err(),
                want,
                "{what}"
            );
            assert_eq!(
                respell_admissible_projected(&session, row, count, false).err(),
                want,
                "{what}"
            );
            assert_eq!(
                placement_certificate(&session, row, count, target, false)
                    .and_then(|c| c.admissible())
                    .err(),
                want,
                "{what}"
            );
        }
    });
    let plain = src.replace("HEAD((*p))", "p->legacy::B");
    each_mode_of(&["20"], "dtor_plain", &plain, |fe, what| {
        let site = fe.ast.written_refs.object_site(component(fe, 3, "legacy")).unwrap();
        assert_eq!(site.gaps(), ObjectLookupGaps::NOT_KNOWN, "{what}");
        assert!(site.rows().is_empty(), "{what}");
    });
    let method = plain.replace("~B()", "m()").replace("struct B { m()", "struct B { void m()");
    each_mode_of(&["20"], "method_plain", &method, |fe, what| {
        let site = fe.ast.written_refs.object_site(component(fe, 3, "legacy")).unwrap();
        assert!(site.gaps().is_empty(), "{what}");
        assert_eq!(site.rows().len(), 1, "{what}");
        assert_eq!(site.rows()[0].outcome, ObjectLookupOutcome::NotFound, "{what}");
    });
}

#[test]
fn access_tokens_prevent_assuming_a_free_qualifier() {
    let src = "#define TAIL ::~T()
#define DOT .
namespace legacy { struct B { ~B() {} }; }
struct Own { struct acme { struct B { ~B() {} }; }; };
struct X : Own, legacy::B {};
template <class T> void f() { X x; x.legacy::B TAIL; }
template <class T> void g() { X x; x DOT legacy::B TAIL; }
int main() { f<legacy::B>(); g<legacy::B>(); }";
    each_mode_of(&["20"], "dot", src, |fe, what| {
        for line in [6, 7] {
            let row = component(fe, line, "legacy");
            assert_eq!(renamed(fe, row, "acme")[0], Err(R::NoEvidence), "{what} line {line}");
        }
    });
    let src = "namespace legacy { template <class T> struct V { ~V() {} typedef V S; int m() { return 1; } }; typedef V<int> A;
struct Alt { template <class T> struct V { ~V() {} }; }; struct Own { typedef Alt acme; typedef Alt legacy; };
struct X : Own, V<int> {};
#define TAIL ::~T()
namespace deep { template <class T> void f() { X *p = 0; p->template V<int> TAIL; } }
}
int main() {}";
    each_mode_of(&["20"], "template", src, |fe, what| {
        // V is the first component. Insert the single new namespace
        // component before V, leaving the template-id intact.
        let legacy = legacy_namespace(fe);
        let names = [fe.ast.symbols().intern("acme")];
        let rename = [(legacy, &names[..])];
        let edited = NsCounterfactual { rename_ns: &rename, ..NsCounterfactual::NONE };
        let session = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &edited);
        let row = component(fe, 5, "V");
        assert_eq!(
            respell_admissible(&session, row, 0, NsRef::Real(legacy), false),
            Err(R::NoEvidence),
            "{what}"
        );
    });
}

fn kept(fe: &FrontEnd<'_, '_>, text: &str) -> R {
    let session =
        RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
    let row = delivered(fe, text, 0);
    session
        .check_kept_qualified_refs_in_file(fe.main_file.unwrap())
        .into_iter()
        .find(|check| check.row == row)
        .unwrap()
        .verdict
        .unwrap_err()
        .reason
}

#[test]
fn kept_qualifiers_lose_only_successful_answers() {
    let src = "#define HEAD(o) o.legacy::B
namespace legacy { struct B { ~B() {} }; }
struct X : legacy::B {};
template <class T> void f(T x) { HEAD(x)::~B(); }
int main() { f(X()); }";
    each_mode_of(&["20"], "kept_b", src, |fe, what| {
        assert_eq!(kept(fe, "B"), R::DependentMemberQualifier, "{what}");
    });
    let src = "#define CALL(o) o.legacy::B::m()
namespace legacy { struct B { int m() { return 1; } }; }
template <class T> int f() { struct M : legacy::B {}; struct L : M {}; L x; return CALL(x); }
int main() { return f<int>(); }";
    each_mode_of(&["20"], "kept_m", src, |fe, what| {
        assert_eq!(kept(fe, "m"), R::DependentName, "{what}");
    });
}

#[test]
fn stringized_landings_keep_their_earlier_refusals() {
    let src = r#"#define LOG(...) (puts(#__VA_ARGS__), __VA_ARGS__)
extern "C" int puts(const char *);
namespace legacy { struct B { int m() { return 1; } }; }
struct Own { struct acme { struct B { int m() { return 2; } }; }; };
struct X : Own, legacy::B {};
int f(X *p) { return LOG(p->legacy::B::m()); }
template <class T> int g() { struct L : X {}; L l; return LOG(l.legacy::B::m()); }
int main() { X x; return f(&x) + g<int>(); }"#;
    each_mode_of(&["20"], "log", src, |fe, what| {
        let legacy = legacy_namespace(fe);
        let names = [fe.ast.symbols().intern("acme")];
        let rename = [(legacy, &names[..])];
        let edited = NsCounterfactual { rename_ns: &rename, ..NsCounterfactual::NONE };
        let session = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &edited);
        let target = NsRef::Real(legacy);
        // Ask about the terminal in f and the edited namespace prefix in g.
        let f = delivered(fe, "m", 0);
        let g = delivered(fe, "legacy", 1);
        assert_eq!(
            respell_stringized_argument_admissible(&session, f, 1, target, false).err(),
            Some(R::NotNamespaceMember),
            "{what}"
        );
        let cert = stringized_argument_certificate(&session, g, 1, target, false).unwrap();
        assert_eq!(cert.admissible(), Err(R::Landing(LandingReason::StringizedUnknown)), "{what}");
    });
}

#[test]
fn pointer_declarators_have_no_object_and_unchanged_macro_names_stand() {
    let src = "#define TAILP ::*pm
#define ID(...) __VA_ARGS__
namespace legacy { struct B { int d; }; }
int ::legacy::B TAILP = 0; // A
namespace n { ID(int legacy::B TAILP = 0;) } // B";
    each_mode_of(&["20"], "ptr", src, |fe, what| {
        assert_eq!(
            renamed(fe, component(fe, 4, "legacy"), "legacy")[0],
            Ok(vec!["legacy".to_owned()]),
            "{what}"
        );
        assert_eq!(
            renamed(fe, delivered(fe, "legacy", 0), "acme")[0],
            Ok(vec!["acme".to_owned()]),
            "{what}"
        );
    });
    let src = "#define HEAD(o) o.legacy::B
namespace legacy { struct B { ~B() {} }; }
struct X : legacy::B {};
template <class T> void f() { X x; HEAD(x)::~T(); }
int main() { f<legacy::B>(); }";
    each_mode_of(&["20"], "unchanged", src, |fe, what| {
        assert_eq!(
            renamed(fe, delivered(fe, "legacy", 0), "legacy")[0],
            Ok(vec!["legacy".to_owned()]),
            "{what}"
        );
    });
}
