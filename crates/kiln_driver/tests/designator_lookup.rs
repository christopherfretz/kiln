//! End-of-unit redeclaration lookup through the driver API.

mod scratch;

use kiln_ast::decl::DeclKind;
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{DesignatorError, DesignatorOptions, designator_lookup, with_designator_session};

fn parse(src: &str, check: impl FnOnce(&FrontEnd<'_, '_>) + Send) {
    parse_with_args(src, &["-std=c++23"], check);
}

fn parse_with_args(src: &str, options: &[&str], check: impl FnOnce(&FrontEnd<'_, '_>) + Send) {
    let dir = scratch::scratch("designator-lookup");
    let file = dir.join("input.cpp");
    std::fs::write(&file, src).unwrap();
    let args = options
        .iter()
        .copied()
        .chain(["-fsyntax-only", file.to_str().unwrap()])
        .map(str::to_owned)
        .collect::<Vec<_>>();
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
fn trailing_parameter_comma_is_an_invalid_designator() {
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        parse_with_args(
            "namespace n { void ov(int); void ov(int, ...); }",
            &["-std=c++20", compat],
            |tu| {
                let options = DesignatorOptions::default();
                let ordinary = designator_lookup(tu, "n::ov(int)", options).unwrap();
                let variadic = designator_lookup(tu, "n::ov(int, ...)", options).unwrap();
                assert_eq!(ordinary.len(), 1);
                assert_eq!(variadic.len(), 1);
                assert_ne!(ordinary, variadic);
                assert_eq!(
                    designator_lookup(tu, "n::ov(int,)", options),
                    Err(DesignatorError::InvalidDesignator)
                );
                with_designator_session(tu, |session| {
                    assert_eq!(session.lookup("n::ov(int)", options).unwrap(), ordinary);
                    assert_eq!(
                        session.lookup("n::ov(int,)", options),
                        Err(DesignatorError::InvalidDesignator)
                    );
                    assert_eq!(session.lookup("n::ov(int...)", options).unwrap(), variadic);
                    assert_eq!(session.lookup("n::ov(int, ...)", options).unwrap(), variadic);
                })
                .unwrap();
            },
        );
    }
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
           void object(this S&, int);
         };
         using Alias = S;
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
                ("n::S::object(this S&, int)", DeclKind::CXXMethod),
                ("n::operator+(S, S)", DeclKind::Function),
                ("n::operator\"\"_size(unsigned long long)", DeclKind::Function),
            ] {
                let decls = lookup(name).unwrap_or_else(|e| panic!("{name}: {e:?}"));
                assert_eq!(decls.len(), 1, "{name}");
                assert_eq!(tu.ast.decls.get(decls[0]).kind(), kind, "{name}");
            }
            assert_eq!(lookup("n::Alias::S(int)").unwrap(), constructors[1..]);
            assert_eq!(lookup("n::Alias::~S()").unwrap(), lookup("n::S::~S()").unwrap());
            assert!(lookup("n::Alias::Alias()").is_err());
            assert_eq!(lookup("n::S::~Wrong()"), Err(DesignatorError::InvalidDesignator));
            assert_eq!(lookup("n::Alias::~Alias()"), Err(DesignatorError::InvalidDesignator));
            assert_eq!(lookup("n::S::object(S&, int)"), Err(DesignatorError::NotFound));
        },
    );
}

#[test]
fn terminal_template_ids_select_existing_specializations() {
    parse(
        "namespace n {
           template<class T> int only(T);
           template<> int only<int>(int);
           int mixed(int);
           template<class T> int mixed(T);
           template<> int mixed<int>(int);
           template<class T> int same(int);
           template<class T = int> struct Box;
           template<> struct Box<int> { void member(int); };
           template<class T> struct Box<T*> { void pointer_member(); };
           Box<long*> object;
           template<class T = int> inline int var = 0;
           template<> inline int var<int> = 1;
         }",
        |tu| {
            let lookup = |name| designator_lookup(tu, name, DesignatorOptions::default());
            let only = lookup("n::only<int>").unwrap();
            assert_eq!(only.len(), 1);
            for spelling in ["n::only<int>(int)", "n::only<>(int)", "n::template only<int>"] {
                assert_eq!(lookup(spelling).unwrap(), only, "{spelling}");
            }
            for spelling in ["n::only(int)", "n::same(int)", "n::only<long>"] {
                assert_eq!(lookup(spelling), Err(DesignatorError::NotFound), "{spelling}");
            }
            assert_eq!(lookup("n::mixed(int)").unwrap().len(), 1);
            assert_ne!(lookup("n::mixed(int)").unwrap(), lookup("n::mixed<int>(int)").unwrap());
            for (spelling, kind) in [
                ("n::Box", DeclKind::ClassTemplate),
                ("n::Box<int>::member(int)", DeclKind::CXXMethod),
                ("n::Box<long*>::pointer_member()", DeclKind::CXXMethod),
                ("n::var", DeclKind::VarTemplate),
            ] {
                let ids = lookup(spelling).unwrap_or_else(|e| panic!("{spelling}: {e:?}"));
                assert_eq!(ids.len(), 1, "{spelling}");
                assert_eq!(tu.ast.decls.get(ids[0]).kind(), kind, "{spelling}");
            }
            for (spelling, primary) in
                [("n::Box<int>", "n::Box"), ("n::Box<long*>", "n::Box"), ("n::var<int>", "n::var")]
            {
                let ids = lookup(spelling).unwrap_or_else(|e| panic!("{spelling}: {e:?}"));
                assert_eq!(ids.len(), 1, "{spelling}");
                let (_, spec) = tu.ast.spec_info(ids[0]).expect("registered specialization");
                assert_eq!(lookup(primary).unwrap(), vec![tu.ast.first(spec.template)]);
            }
            assert_eq!(lookup("n::Box<>").unwrap(), lookup("n::Box<int>").unwrap());
            assert_eq!(lookup("n::var<>").unwrap(), lookup("n::var<int>").unwrap());
            for spelling in ["n::Box<short>", "n::var<short>", "n::Box<char*>::pointer_member()"] {
                assert_eq!(lookup(spelling), Err(DesignatorError::NotFound), "{spelling}");
            }
        },
    );
}

#[test]
fn session_keeps_inherited_defaults_and_reuses_the_finished_unit() {
    parse(
        "namespace s {
           template<class T, class U = T, int N = sizeof(U)> struct Two;
           template<class T, class U, int N> struct Two { void m(U); };
           template<class T, class U = T> void f(U);
           template<class T, class U> void f(U) {}
           template void f<int>(int);
           Two<int> two;
         }",
        |tu| {
            with_designator_session(tu, |session| {
                let mut lookup = |name: &str| session.lookup(name, DesignatorOptions::default());
                let member = lookup("s::Two<int>::m(int)").unwrap();
                assert_eq!(member.len(), 1);
                assert_eq!(lookup("s::Two<int, int, sizeof(int)>::m").unwrap(), member);
                assert_eq!(
                    lookup("s::Two<int>").unwrap(),
                    lookup("s::Two<int, int, sizeof(int)>").unwrap()
                );
                assert_eq!(lookup("s::f<int>").unwrap(), lookup("s::f<int, int>(int)").unwrap());
                assert_eq!(lookup("s::Two<short>::m"), Err(DesignatorError::NotFound));
                assert_eq!(lookup("s::Two<short>"), Err(DesignatorError::NotFound));
                for _ in 0..24 {
                    assert_eq!(lookup("s::Unknown::m"), Err(DesignatorError::InvalidQualifier));
                    assert_eq!(lookup("s::Two<int>::missing"), Err(DesignatorError::NotFound));
                    assert_eq!(lookup("s::Two<int>::m(int)").unwrap(), member);
                }
            })
            .unwrap();
        },
    );
}

#[test]
fn session_type_definitions_do_not_change_later_queries() {
    parse(
        "namespace n {
           struct Inc;
           void g(int*);
           template<int> struct A { void m(); };
           A<8> object;
         }",
        |tu| {
            let options = DesignatorOptions::default();
            let size = "n::A<sizeof(n::Inc)>::m";
            assert_eq!(
                designator_lookup(tu, size, options),
                Err(DesignatorError::InvalidDesignator)
            );
            with_designator_session(tu, |session| {
                let original = session.lookup("n::A<8>::m", options).unwrap();
                assert_eq!(session.lookup(size, options), Err(DesignatorError::InvalidDesignator));
                let defines = "n::g(int[sizeof(struct n::Inc { int a; int b; })])";
                assert_eq!(
                    session.lookup(defines, options),
                    Err(DesignatorError::InvalidDesignator)
                );
                assert_eq!(session.lookup(size, options), Err(DesignatorError::InvalidDesignator));
                assert_eq!(session.lookup("n::A<8>::m", options).unwrap(), original);
            })
            .unwrap();
        },
    );
}

#[test]
fn session_repeats_new_elaborated_type_diagnostics() {
    parse("namespace n { enum Existing : int; void ov(int); void ov(Existing); }", |tu| {
        let options = DesignatorOptions::default();
        with_designator_session(tu, |session| {
            let existing = session.lookup("n::ov(Existing)", options).unwrap();
            for _ in 0..3 {
                assert_eq!(
                    session.lookup("n::ov(enum NewEnum)", options),
                    Err(DesignatorError::InvalidDesignator)
                );
                assert_eq!(
                    session.lookup("n::ov(NewEnum)", options),
                    Err(DesignatorError::InvalidDesignator)
                );
                assert_eq!(session.lookup("n::ov(enum Existing)", options).unwrap(), existing);
            }
        })
        .unwrap();
    });
}

#[test]
fn session_instantiation_cannot_supply_a_friend_to_a_later_query() {
    parse(
        "namespace n {
           template<int N> struct Flag { friend constexpr int on(Flag<N>); };
           template<int N> struct Def { friend constexpr int on(Flag<N>) { return 8; } };
           template<int N> struct A { void m(); };
           Flag<1> flag;
           A<1> a1;
           A<8> a8;
         }",
        |tu| {
            let options = DesignatorOptions::default();
            let uses_friend = "n::A<on(n::flag)>::m";
            let before = designator_lookup(tu, uses_friend, options);
            assert_eq!(before, Err(DesignatorError::InvalidQualifier));
            with_designator_session(tu, |session| {
                let one = session.lookup("n::A<1>::m", options).unwrap();
                assert_eq!(session.lookup("n::A<sizeof(n::Def<1>)>::m", options).unwrap(), one);
                assert_eq!(session.lookup(uses_friend, options), before);
                assert_eq!(session.lookup("n::A<1>::m", options).unwrap(), one);
            })
            .unwrap();
        },
    );
}

#[test]
fn failed_member_designators_leave_the_next_query_at_rest() {
    parse(
        "namespace n {
           struct P { int pf(); int a; };
           template<class T> struct B { int bm; };
           template<int N> struct A { void m(); };
           constexpr int nine = 1;
           B<char> b;
           A<1> a;
         }",
        |tu| {
            let options = DesignatorOptions::default();
            let cases = [
                "n::A<n::P::pf>::m",
                "n::A<n::nine>::m",
                "n::A<n::P::a>::m",
                "n::A<1>::m",
                "n::A<n::B<char>::bm>::m",
                "n::A<sizeof(char)>::m",
                "n::A<1>::missing",
                "n::Unknown::m",
                "n::A<",
                "n::A<n::P::pf>",
                "n::A<n::P::a>",
                "n::A<n::B<char>::bm>",
            ];
            let expected = cases.map(|text| designator_lookup(tu, text, options));
            assert_eq!(expected[0], Err(DesignatorError::InvalidQualifier));
            assert!(expected[2].is_err());
            assert!(expected[4].is_err());
            assert_eq!(expected[1].as_ref().unwrap().len(), 1);
            assert_eq!(expected[1], expected[3]);
            assert_eq!(expected[3], expected[5]);
            with_designator_session(tu, |session| {
                let mut compare = |i| {
                    assert_eq!(&session.lookup(cases[i], options), &expected[i], "{}", cases[i]);
                };
                for i in 0..cases.len() {
                    compare(i);
                }
                let mut seed = 0x25bc_7a21u32;
                for _ in 0..200 {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    compare(((seed >> 16) as usize) % cases.len());
                }
            })
            .unwrap();
        },
    );
}

#[test]
fn designators_report_pending_member_errors_in_nested_decltype_operands() {
    parse(
        "namespace n {
           struct P { int pf(); int field; };
           template<class T> struct Tm { int tm(); };
           template<class T, class U = decltype(T::pf, 0)> struct DT { void dt(); };
           template<int N> struct A { void m(); };
           A<1> a;
           void g(int);
           void g(DT<P, int>*);
         }",
        |tu| {
            let options = DesignatorOptions::default();
            let invalid = [
                "n::missing(decltype(n::P::pf, 0))",
                "n::g(decltype(n::P::pf, 0))",
                "n::g(decltype(n::Tm<int>::tm, 0))",
                "n::g(n::DT<n::P>*)",
                "n::g(decltype(true ? 0 : (n::P::pf, 0)))",
            ];
            let valid = "n::A<1>::m";
            let member = designator_lookup(tu, valid, options).unwrap();
            let overload = designator_lookup(tu, "n::g(int)", options).unwrap();
            with_designator_session(tu, |session| {
                for text in invalid {
                    assert_eq!(
                        session.lookup(text, options),
                        Err(DesignatorError::InvalidDesignator),
                        "{text}"
                    );
                    assert_eq!(session.lookup(valid, options).unwrap(), member, "after {text}");
                    assert_eq!(
                        designator_lookup(tu, text, options),
                        Err(DesignatorError::InvalidDesignator),
                        "{text}"
                    );
                }
                for text in ["n::A<n::P::pf>::m", "n::DT<n::P>::dt", "n::DT<n::P>::nope"] {
                    assert_eq!(
                        session.lookup(text, options),
                        Err(DesignatorError::InvalidQualifier),
                        "{text}"
                    );
                    assert_eq!(
                        designator_lookup(tu, text, options),
                        Err(DesignatorError::InvalidQualifier),
                        "{text}"
                    );
                    assert_eq!(session.lookup(valid, options).unwrap(), member, "after {text}");
                }
                for text in ["n::g(decltype(n::P::field, 0))", "n::g(decltype(&n::P::pf, 0))"] {
                    assert_eq!(session.lookup(text, options).unwrap(), overload, "{text}");
                    assert_eq!(session.lookup(valid, options).unwrap(), member, "after {text}");
                }
            })
            .unwrap();
        },
    );
}

#[test]
fn session_rejects_declarative_splice_qualifiers() {
    parse_with_args(
        "namespace n { struct C { C(); static void sdm(); }; void ov(int); }",
        &["-std=c++26", "-freflection"],
        |tu| {
            let options = DesignatorOptions::default();
            with_designator_session(tu, |session| {
                for text in ["[:^^n::C:]::sdm", "[:^^n:]::ov(int)", "[:^^n::C:]::C()"] {
                    assert_eq!(
                        session.lookup(text, options),
                        Err(DesignatorError::InvalidDesignator),
                        "{text}"
                    );
                }
                assert_eq!(session.lookup("n::C::sdm", options).unwrap().len(), 1);
            })
            .unwrap();
        },
    );
}

#[test]
fn libstdcxx_string_inherits_forward_declaration_defaults() {
    let dir = scratch::scratch("designator-libstdcxx");
    let source = dir.join("string.cpp");
    std::fs::write(
        &source,
        "\
#if __has_include(<bits/stdc++.h>)
#include <bits/stdc++.h>
#else
#include <string>
#endif
std::string str;
int use() { return str.size(); }
",
    )
    .unwrap();
    let args = ["-std=c++20", "-stdlib=libstdc++", "-fsyntax-only", source.to_str().unwrap()]
        .map(str::to_owned);
    let report = run_front_end("kiln++", &args, FrontEndOptions::default(), |tu| {
        if tu.diags.error_count() != 0 {
            return;
        }
        with_designator_session(tu, |session| {
            let mut lookup = |name| session.lookup(name, DesignatorOptions::default()).unwrap();
            let member = lookup("std::basic_string<char>::size");
            let class = lookup("std::basic_string<char>");
            assert_eq!(member.len(), 1);
            assert_eq!(class.len(), 1);
            assert_eq!(lookup("std::__cxx11::basic_string<char>::size"), member);
            assert_eq!(lookup("std::__cxx11::basic_string<char>"), class);
        })
        .unwrap();
    })
    .unwrap();
    if let Some(error) = &report.first_error
        && error.id == Some(kiln_diag::DiagId::pp_file_not_found)
        && error.args == ["string"]
    {
        return;
    }
    assert_eq!((report.errors, report.value), (0, Some(())), "{:?}", report.first_error);
}

#[test]
fn excludes_implicit_special_members_and_uninstantiated_hidden_friends() {
    parse(
        "namespace n {
           struct P {};
           struct Q {};
           P copy(P& p) { return p; }
           void assign(P& a, P& b) { a = b; }
           template<class T> struct W {
               friend void wf(W) {}
               template<class U> friend void generic(W, U) {}
           };
           struct Ordinary { template<class U> friend void ordinary(Ordinary, U) {} };
           W<int> w;
         }",
        |tu| {
            let mut opts = DesignatorOptions::default();
            opts.include_hidden_friends = true;
            let lookup = |name| designator_lookup(tu, name, opts);
            for s in ["n::P::P", "n::Q::Q", "n::P::~P", "n::P::operator="] {
                assert_eq!(lookup(s), Err(DesignatorError::NotFound), "{s}");
            }
            assert_eq!(lookup("decltype(n::w)::wf"), Err(DesignatorError::InvalidDesignator));
            let concrete = lookup("n::wf(n::W<int>)").unwrap();
            assert_eq!(concrete.len(), 1);
            assert_eq!(lookup("n::wf").unwrap(), concrete);
            assert_eq!(lookup("n::generic").unwrap().len(), 1);
            assert_eq!(lookup("n::ordinary").unwrap().len(), 1);
        },
    );
}

#[test]
fn declaration_types_reuse_builtins_and_preserve_nested_noexcept() {
    parse(
        "namespace n {
           void va(__builtin_va_list);
           void integer(__type_pack_element<1, short, __int128_t>);
           void callback(void (*)());
           void callback(void (*)() noexcept);
         }",
        |tu| {
            let lookup = |name| designator_lookup(tu, name, DesignatorOptions::default());
            for (bare, typed) in [
                ("n::va", "n::va(__builtin_va_list)"),
                ("n::integer", "n::integer(__type_pack_element<1, short, __int128_t>)"),
            ] {
                assert_eq!(lookup(typed).unwrap(), lookup(bare).unwrap(), "{typed}");
            }
            let callbacks = lookup("n::callback").unwrap();
            assert_eq!(callbacks.len(), 2);
            assert_eq!(lookup("n::callback(void (*)())").unwrap(), callbacks[..1]);
            assert_eq!(lookup("n::callback(void (*)() noexcept)").unwrap(), callbacks[1..]);
        },
    );
}

#[test]
fn query_uses_the_importing_units_module_visibility() {
    use std::path::Path;
    use std::process::Command;

    let dir = scratch::scratch("designator-module");
    std::fs::write(
        dir.join("m.cppm"),
        "export module m;
         export namespace n { struct S {}; int available(S); }
         namespace n { int available(int); int hidden(); }",
    )
    .unwrap();
    let kiln = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let output = Command::new(kiln)
        .current_dir(&dir)
        .args(["-std=c++20", "--precompile", "m.cppm", "-o", "m.pcm"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let input = dir.join("use.cpp");
    std::fs::write(&input, "import m;").unwrap();
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-fmodule-file=m={}", dir.join("m.pcm").display()),
        input.display().to_string(),
    ];
    let report = run_front_end("kiln++", &args, FrontEndOptions::default(), |tu| {
        let lookup = |name| designator_lookup(tu, name, DesignatorOptions::default());
        let bare = lookup("n::available").unwrap();
        assert_eq!(bare.len(), 1);
        assert_eq!(lookup("n::available(S)").unwrap(), bare);
        assert_eq!(lookup("n::available(int)"), Err(DesignatorError::NotFound));
        assert_eq!(lookup("n::hidden()"), Err(DesignatorError::NotFound));
    })
    .unwrap();
    assert_eq!((report.errors, report.value), (0, Some(())), "{:?}", report.first_error);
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
            let mut include = DesignatorOptions::default();
            include.include_hidden_friends = true;
            assert_eq!(designator_lookup(tu, "n::hidden(S)", include).unwrap().len(), 1);
        },
    );
}

#[test]
fn terminal_lookup_requires_a_declaration_in_the_nominated_scope() {
    parse(
        "int global(int);
         namespace a { int f(int); struct Base { static void inherited(); }; }
         namespace b {
           using namespace a;
           struct Derived : a::Base {};
           void block() { extern int local(int); }
         }",
        |tu| {
            let lookup = |name| designator_lookup(tu, name, DesignatorOptions::default());
            assert_eq!(lookup("::global(int)").unwrap(), lookup("::global").unwrap());
            assert_eq!(lookup("global(int)"), Err(DesignatorError::InvalidDesignator));
            assert!(lookup("a::f(int)").is_ok());
            assert_eq!(lookup("b::f(int)"), Err(DesignatorError::NotFound));
            assert_eq!(lookup("b::Derived::inherited()"), Err(DesignatorError::NotFound));
            let mut include = DesignatorOptions::default();
            include.include_hidden_friends = true;
            assert_eq!(
                designator_lookup(tu, "b::local(int)", include),
                Err(DesignatorError::NotFound)
            );
        },
    );
}
