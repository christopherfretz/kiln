//! The GNU spelling of a declaration does not establish the spelling of
//! its thunk, tables, descriptors, reference temporaries or parameter objects.

use super::super::{compilers, level_of, nm, parse, rows_of, text};
use kiln_abi::mangle::decl_name;
use kiln_abi::unit_symbols::Reason::{KnownDivergence, NotModelled};
use kiln_abi::unit_symbols::{Compiler, Reason, Role, Subject, unit_symbols};

const BASES: &str = "
struct L { virtual void f() {} };
struct R { virtual void f() {} };
template<auto p> auto get() { return &p; }
";

/// D needs a secondary thunk and a table with RTTI. Taking both addresses
/// makes the reference temporary and the parameter object observable.
/// Check the roles even on hosts without any of the compilers.
fn check(src: &str, reasons: [Option<Reason>; 3]) {
    let (real, _) = compilers();
    for v in [13, 14, 16, 19, 22] {
        let compiler = if v > 16 { Compiler::clang(v) } else { Compiler::gnu(v) };
        let reason = match v {
            13 => reasons[0],
            14 => reasons[1],
            16 => reasons[2],
            _ => None,
        };
        let tu = parse(src, level_of(compiler));
        let ast = &tu.ast;
        let symbols = real.iter().find(|r| r.compiler == compiler).map(|r| nm(r, "plain", src));
        if let Some(names) = &symbols {
            for prefix in ["_ZTV", "_ZTI", "_ZTS"] {
                assert!(
                    names.iter().any(|n| n.starts_with(prefix) && n.contains("1D")),
                    "{compiler:?} {prefix} in {src}"
                );
            }
            for prefix in ["_ZTh", "_ZGR", "_ZTA"] {
                assert!(
                    names.iter().any(|n| n.starts_with(prefix)),
                    "{compiler:?} {prefix} in {src}"
                );
            }
        }
        let mut counts = [0; 6];
        for (subject, role, answer) in unit_symbols(ast, compiler) {
            if answer == Err(Reason::Dependent) {
                continue;
            }
            let is_d = || match subject {
                Subject::Decl(d) => decl_name(ast, d) == "D",
                Subject::Type(q) => {
                    ast.types.as_record(q).is_some_and(|d| decl_name(ast, d) == "D")
                }
            };
            let i = match role {
                Role::Vtable if is_d() => 0,
                Role::Typeinfo if is_d() => 1,
                Role::TypeinfoName if is_d() => 2,
                Role::Thunk { slot: Some(_) } => 3,
                Role::ReferenceTemporary { .. } => 4,
                Role::TemplateParameterObject => 5,
                _ => continue,
            };
            counts[i] += 1;
            assert_eq!(
                answer.as_ref().err().copied(),
                reason,
                "{compiler:?} {role:?} {answer:?} in {src}"
            );
            if let (Some(names), Ok(n)) = (&symbols, answer) {
                assert!(names.contains(&text(&n)), "{compiler:?} {role:?} {n:?} in {src}");
            }
        }
        assert_eq!(counts, [1; 6], "{compiler:?} in {src}");
    }
}

const KNOWN: [Option<Reason>; 3] = [Some(KnownDivergence); 3];
const CONSTRAINED: [Option<Reason>; 3] =
    [Some(KnownDivergence), Some(NotModelled), Some(NotModelled)];

/// The template argument occurs in all six names, including the type of
/// the parameter object. Numbering a closure like clang is insufficient.
#[test]
fn a_closure_or_constraint_in_each_name() {
    let body = "
template<class T> struct D : L, R { void f() override {} };
template<class T> struct P { int n; };
template<class T> const int* probe(T) {
    static const int& ref = 1;
    D<T> d;
    auto p = get<P<T>{2}>();
    return &ref;
}
";
    let control = "const int* u = probe(1);";
    check(&format!("{BASES}{body}{control}"), [None; 3]);
    let constrained =
        body.replace("template<class T>", "template<class T> requires (sizeof(T) > 1)");
    check(&format!("{BASES}{constrained}{control}"), CONSTRAINED);
    for call in [
        "static const int* f() { return probe([]{}); } const int* u = f();",
        "const int* u = probe([]{});",
        "template<class T> struct S { const int* p = probe([]{}); }; S<int> s;",
        "struct S { S() { probe([]{}); } }; S s;",
        "struct S { ~S() { probe([]{}); } }; S s;",
    ] {
        check(&format!("{BASES}{body}{call}"), KNOWN);
    }
    let numbered = "inline const int* f() { return probe([]{}); } const int* u = f();";
    check(&format!("{BASES}{body}{numbered}"), [Some(NotModelled); 3]);
}

/// A local class alone would be `NotModelled`. Walk its enclosing name too.
/// a structor, an internal template or a scoped name can tell us more.
#[test]
fn the_enclosing_function_of_a_local_class_and_a_static_reference() {
    let body = "{
    struct D : L, R { void f() override {} }; D d;
    struct P { int i; }; auto p = get<P{2}>();
    static const int& q = 1; out = &q;
}";
    let check_local = |before: &str, after: &str, reasons| {
        check(&format!("{BASES} const int* out; {before} {body} {after}"), reasons);
    };
    check_local("struct S { S()", "}; S s;", KNOWN);
    check_local("struct S { ~S()", "}; S s;", KNOWN);
    let call = "void g() { foo<int>(); }";
    check_local("template<class T> static void foo()", call, KNOWN);
    check_local("template<class T> static void foo(); template<> void foo<int>()", call, KNOWN);
    check_local("template<class T> requires (sizeof(T)>1) void foo()", call, CONSTRAINED);
    let null = "void g() { foo<int>(nullptr); }";
    check_local(
        "
namespace n { template<class T> struct X { static constexpr bool value = true; }; }
template<bool> struct B {};
template<class T> void foo(B<n::X<T>::value>*)",
        null,
        KNOWN,
    );
    // In decltype the scoped name is not looked into for the reason.
    check_local(
        "
namespace n { template<class T> struct X { static constexpr bool value = true; }; }
template<class T> void foo(decltype(n::X<T>::value))",
        "void g() { foo<int>(true); }",
        [Some(NotModelled); 3],
    );
    check_local(
        "
namespace n { template<class T> constexpr bool test() { return true; } }
template<bool> struct B {};
template<class T> void foo(B<n::test<T>()>*)",
        null,
        KNOWN,
    );
}

/// The name of a reference can also be a variable template specialization.
/// With C linkage only the name of the derived symbol has a namespace.
#[test]
fn the_reference_itself_does_not_prove_its_temporary() {
    for src in [
        "template<class T> static const int& q = 1; const int* p = &q<int>;",
        "template<class T> static const int& q = 1; template<> const int& q<int> = 2; const int* p = &q<int>;",
        "namespace n { template<class T> static const int& q = 1; template<> const int& q<int> = 2; } const int* p = &n::q<int>;",
        "namespace n { extern \"C\" { const int& r = 1; } } const int* p = &n::r;",
    ] {
        for v in [13, 14, 16] {
            let mut rows =
                rows_of(src, Compiler::gnu(v), |r| matches!(r, Role::ReferenceTemporary { .. }));
            rows.retain(|(_, answer)| *answer != Err(Reason::Dependent));
            assert_eq!(
                rows,
                [(Role::ReferenceTemporary { index: 0 }, Err(KnownDivergence))],
                "g++ {v} in {src}"
            );
        }
    }
}

/// The return type of a non-template function and the variable's type are
/// absent from the name. Their ABI tags still matter.
#[test]
fn an_unwritten_type_keeps_the_thunk_and_temporary_unproved() {
    for arg in [
        "template<int> struct A { int n; }; using Q = A<1>;",
        "template<class T> requires (sizeof(T)>1) struct A { int n; }; using Q = A<int>;",
        "inline auto a = []{}; template<class T> struct A { int n; }; using Q = A<decltype(a)>;",
    ] {
        let src = format!(
            "{arg}
struct L {{ virtual Q f() {{ return {{}}; }} }};
struct R {{ virtual Q f() {{ return {{}}; }} }};
struct D : L, R {{ Q f() override {{return {{}};}} }}; D d;
namespace n {{ const Q& ref = Q{{1}}; }}"
        );
        for v in [13, 14, 16] {
            let rows = rows_of(&src, Compiler::gnu(v), |r| {
                matches!(r, Role::Thunk { slot: Some(_) } | Role::ReferenceTemporary { .. })
            });
            assert_eq!(
                rows,
                [
                    (Role::Thunk { slot: Some(0) }, Err(NotModelled)),
                    (Role::ReferenceTemporary { index: 0 }, Err(NotModelled)),
                ],
                "g++ {v} in {src}"
            );
        }
    }
}

/// g++ uses its own C4 or D4 spelling for the temporary of r
/// (`_ZGRZN1TC4EvE1r_` in the constructor). The known limit is the
/// refusal reason. Looking up the local index checks G first.
#[test]
fn a_local_type_is_checked_before_the_reference_temporary() {
    for function in ["T", "~T"] {
        for init in
            ["enum G { z }; static const G& r = z;", "struct G {}; static const G& r = G{};"]
        {
            let src =
                format!("const void* p; struct T {{ {function}() {{ {init} p = &r; }} }}; T t;");
            for v in [13, 14, 16] {
                let rows = rows_of(&src, Compiler::gnu(v), |r| {
                    matches!(r, Role::ReferenceTemporary { .. })
                });
                assert_eq!(
                    rows,
                    [(Role::ReferenceTemporary { index: 0 }, Err(NotModelled))],
                    "g++ {v} in {src}"
                );
            }
        }
    }
}

/// g++ uses its own spelling for the enclosing static function template.
/// The known limit is the refusal reason for D*. The visibility check
/// stops at D* before reaching the enclosing name. For D the walk reaches it.
#[test]
fn the_descriptor_of_a_pointer_to_a_local_class_is_refused_first() {
    let src = "
namespace std { class type_info { public: virtual ~type_info(); const char* n; }; }
template<class T> static void foo() {
    struct D { virtual void f() {} };
    D d;
    (void)&typeid(d);
    (void)&typeid(D*);
}
void g() { foo<int>(); }
";
    for v in [13, 14, 16] {
        let compiler = Compiler::gnu(v);
        let tu = parse(src, level_of(compiler));
        let ast = &tu.ast;
        let mut counts = [0; 2];
        for (subject, role, answer) in unit_symbols(ast, compiler) {
            let (Subject::Type(q), Role::Typeinfo) = (subject, role) else { continue };
            if answer == Err(Reason::Dependent) {
                continue;
            }
            let pointer = ast.types.is_pointer(q);
            let ty = if pointer { ast.types.pointee(q).unwrap() } else { q };
            if ast.types.as_record(ty).is_some_and(|d| decl_name(ast, d) == "D") {
                let reason = if pointer { NotModelled } else { KnownDivergence };
                assert_eq!(answer, Err(reason), "g++ {v}, pointer = {pointer}");
                counts[usize::from(pointer)] += 1;
            }
        }
        assert_eq!(counts, [1, 1], "g++ {v} descriptors of D and D*");
    }
}
