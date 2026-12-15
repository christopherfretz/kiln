//! Rule T (spec/ast.md §18.14.11): a declaration can reach a template
//! body before a body key exists, or after an earlier call instantiated it.
#![forbid(unsafe_code)]

mod scratch;

use kiln_ast::written_refs::SubstKind;
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

fn check_aliases(source: &str, aliases: &[&str], charged: bool) {
    let dir = scratch::scratch("type-facts-bodies");
    let path = dir.join("bodies.cpp");
    std::fs::write(&path, source).unwrap();
    for compat in [19, 22] {
        let args = [
            "-std=c++20".to_owned(),
            "-fsyntax-only".to_owned(),
            format!("-fclang-compat={compat}"),
            path.to_str().unwrap().to_owned(),
        ];
        let mut options = FrontEndOptions::default();
        options.written_ref_keys = true;
        let report = run_front_end("kiln++", &args, options, |fe| {
            let ast = fe.ast;
            let refs = &ast.written_refs;
            let cert = refs.subst_certified(ast);
            for &alias in aliases {
                let context = || format!("{alias}<int> at compat {compat}\n{source}");
                let name = ast.symbols().get(alias).unwrap_or_else(|| panic!("{}", context()));
                let mut keys = refs.subst_keys().filter(|(_, key)| {
                    key.kind == SubstKind::Alias
                        && ast.decls.get(key.template).name().as_ident() == Some(name)
                });
                let (id, key) = keys.next().unwrap_or_else(|| panic!("missing {}", context()));
                assert!(keys.next().is_none(), "duplicate {}", context());
                assert_eq!(key.unaccounted(), Some(u16::from(charged)), "{}", context());
                assert_eq!(cert[id.index()], !charged, "{}", context());
            }
        })
        .unwrap();
        assert_eq!(report.errors, 0, "compat {compat}: {:#?}\n{source}", report.diagnostics);
        assert!(report.value.is_some());
    }
}

// The concrete walk can prove the non-template wrapper's call. Saving the
// result in a namespace-scope variable must preserve the direct call's proof.
#[test]
fn concrete_body_proves_saved_length() {
    let source = r#"
template<int V> struct Result { static constexpr int value = V; };
template<class C> constexpr int len(const C* s) {
  int n = 0;
  while (s[n]) ++n;
  return n;
}
constexpr int length(const char* s) { return len(s); }
constexpr int ln = length("abc");
template<class T> using Saved = Result<int(ln) + 0 * sizeof(T)>;
template<class T> using Direct = Result<length("abc") + 0 * sizeof(T)>;
static_assert(Saved<int>::value == 3);
static_assert(Direct<int>::value == 3);

template<class C> struct Tr { static constexpr int one() { return 1; } };
constexpr int wrapped() { return Tr<char>::one(); }
constexpr int one = wrapped();
template<class T> using Constant = Result<one + 0 * sizeof(T)>;
static_assert(Constant<int>::value == 1);
"#;
    check_aliases(source, &["Direct", "Constant", "Saved"], false);
}

#[test]
fn concrete_body_proves_saved_char_traits_length() {
    let source = r#"
#include <string>
template<int V> struct Result { static constexpr int value = V; };
constexpr auto ln = std::char_traits<char>::length("abc");
template<class T> using Saved = Result<int(ln) + 0 * sizeof(T)>;
template<class T> using Direct = Result<std::char_traits<char>::length("abc") + 0 * sizeof(T)>;
static_assert(Saved<int>::value == 3);
static_assert(Direct<int>::value == 3);
"#;
    check_aliases(source, &["Direct", "Saved"], false);
}

// The first static_assert instantiates a1<int> before the six holders below.
// Each later reader must see its miss even though no instantiation occurs
// inside that holder. Replacing the exception-specification read with a
// proved comparison keeps both values and removes just the miss.
#[test]
fn warm_body_miss_reaches_each_declaration() {
    let source = r"
#define NARROW int
template<class T> struct Guard { Guard() noexcept(sizeof(T) == sizeof(NARROW)); };
template<bool, class A, class B> struct Pick { using type = A; };
template<class A, class B> struct Pick<false, A, B> { using type = B; };
template<int V> struct Result { static constexpr int value = V; };

using Selected = Pick<noexcept(Guard<long>()), short, long>::type;
template<class T> constexpr int a1() {
  return sizeof(Pick<noexcept(Guard<long>()), short, long>::type);
}
static_assert(a1<int>() > 0);

constexpr int body() { return a1<int>(); }
constexpr int vi = a1<int>();
constexpr int arg(int n = a1<int>()) { return n; }
enum E { ev = a1<int>() };
struct S { int m = a1<int>(); };
typedef char Array[a1<int>()];

template<class T> using Body = Result<body() + 0 * sizeof(T)>;
template<class T> using Init = Result<vi + 0 * sizeof(T)>;
template<class T> using DefaultArg = Result<arg() + 0 * sizeof(T)>;
template<class T> using Enumerator = Result<ev + 0 * sizeof(T)>;
template<class T> using MemberInit = Result<S{}.m + 0 * sizeof(T)>;
template<class T> using ArrayBound = Result<sizeof(Array) + 0 * sizeof(T)>;

constexpr int expected = sizeof(long) == sizeof(NARROW) ? sizeof(short) : sizeof(long);
static_assert(Body<int>::value == expected);
static_assert(Init<int>::value == expected);
static_assert(DefaultArg<int>::value == expected);
static_assert(Enumerator<int>::value == expected);
static_assert(MemberInit<int>::value == expected);
static_assert(ArrayBound<int>::value == expected);
";
    let aliases = ["Body", "Init", "DefaultArg", "Enumerator", "MemberInit", "ArrayBound"];
    for narrow in ["int", "long"] {
        let warm = source.replace("#define NARROW int", &format!("#define NARROW {narrow}"));
        let clean = warm.replace("noexcept(Guard<long>())", "sizeof(long) == sizeof(NARROW)");
        check_aliases(&warm, &aliases, true);
        check_aliases(&clean, &aliases, false);
    }
}
