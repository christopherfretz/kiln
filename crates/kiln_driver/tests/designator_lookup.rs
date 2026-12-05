//! End-of-unit redeclaration lookup through the driver API.

mod scratch;

use kiln_ast::decl::DeclKind;
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{DesignatorError, DesignatorOptions, designator_lookup};

fn parse(src: &str, check: impl FnOnce(&FrontEnd<'_, '_>) + Send) {
    let dir = scratch::scratch("designator-lookup");
    let file = dir.join("input.cpp");
    std::fs::write(&file, src).unwrap();
    let args = ["-std=c++23", "-fsyntax-only", file.to_str().unwrap()].map(str::to_owned);
    let report = run_front_end("kiln++", &args, FrontEndOptions::default(), check).unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
    assert_eq!(report.value, Some(()));
}

#[test]
fn inline_designation_and_exact_parameter_selection() {
    parse(
        "namespace legacy { inline namespace v1 { int s(); }
         using ConstInteger = const int;
         void f(int);
         void f(long);
         void f(double, ...);
         void a(int*);
         }",
        |tu| {
            let lookup = |name| designator_lookup(tu, name, DesignatorOptions::default());
            let s = lookup("legacy::v1::s()").unwrap();
            assert_eq!(s.len(), 1);
            for spelling in ["legacy::v1::s", "legacy::s()", "legacy::s", "::legacy::s()"] {
                assert_eq!(lookup(spelling).unwrap(), s, "{spelling}");
            }
            let overloads = lookup("legacy::f").unwrap();
            assert_eq!(overloads.len(), 3);
            assert_eq!(lookup("legacy::f(ConstInteger)").unwrap(), overloads[..1]);
            assert_eq!(lookup("legacy::f(long)").unwrap(), overloads[1..2]);
            assert_eq!(lookup("legacy::f(double, ...)").unwrap(), overloads[2..]);
            assert_eq!(lookup("legacy::f(short)"), Err(DesignatorError::NotFound));
            assert_eq!(lookup("legacy::a(int[3])").unwrap(), lookup("legacy::a").unwrap());
        },
    );
}

#[test]
fn member_and_operator_declarator_ids() {
    parse(
        "namespace n {
         struct S {
           using I = int;
           S();
           S(int);
           ~S();
           void m(I) const &;
           void m(I) &&;
           int operator()(I) const;
           explicit operator I() const;
         };
         int operator+(S, S);
         int operator\"\"_size(unsigned long long);
         }",
        |tu| {
            let lookup = |name| designator_lookup(tu, name, DesignatorOptions::default());
            let constructors = lookup("n::S::S").unwrap();
            assert_eq!(constructors.len(), 2);
            assert_eq!(lookup("n::S::S(int)").unwrap(), constructors[1..]);
            for (name, kind) in [
                ("n::S::~S()", DeclKind::CXXDestructor),
                ("n::S::m(I) const &", DeclKind::CXXMethod),
                ("n::S::m(I) &&", DeclKind::CXXMethod),
                ("n::S::operator()(I) const", DeclKind::CXXMethod),
                ("n::S::operator I() const", DeclKind::CXXConversion),
                ("n::operator+(S, S)", DeclKind::Function),
                ("n::operator\"\"_size(unsigned long long)", DeclKind::Function),
            ] {
                let decls = lookup(name).unwrap_or_else(|e| panic!("{name}: {e:?}"));
                assert_eq!(decls.len(), 1, "{name}");
                assert_eq!(tu.ast.decls.get(decls[0]).kind(), kind, "{name}");
            }
        },
    );
}

#[test]
fn inline_sibling_ambiguity_and_hidden_friend_policy() {
    parse(
        "namespace n {
           inline namespace a { void f(int); void g(int); int v; }
           inline namespace b { void f(int); void g(long); int v; }
           struct S { friend void hidden(S); friend void visible(S); };
           void visible(S);
         }",
        |tu| {
            let lookup = |name| designator_lookup(tu, name, DesignatorOptions::default());
            for name in ["n::f", "n::f(int)", "n::v"] {
                let Err(DesignatorError::Ambiguous { candidates }) = lookup(name) else {
                    panic!("expected ambiguous designation for {name}");
                };
                assert_eq!(candidates.len(), 2);
            }
            assert_eq!(lookup("n::g").unwrap().len(), 2);
            assert_eq!(lookup("n::g(int)").unwrap(), lookup("n::a::g").unwrap());
            assert_eq!(lookup("n::hidden(S)"), Err(DesignatorError::NotFound));
            assert_eq!(lookup("n::visible(S)").unwrap().len(), 1);
            let include = DesignatorOptions { include_hidden_friends: true };
            assert_eq!(designator_lookup(tu, "n::hidden(S)", include).unwrap().len(), 1);
        },
    );
}
