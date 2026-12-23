//! Every form of WP-5587 as a program with `<<E>>` lines (see [`super::written`]),
//! with the routes of each use: `o` / `q` for one ordinary / qualified route,
//! `incomplete` for a set that lookup could not complete, `-` for no set.

pub(super) const FORMS: &[(&str, &str, &str)] = &[
    (
        "same_opening",
        "o",
        r#"
namespace legacy { enum class E { a = 4 };
<<E>>
int u() { return static_cast<int>(a); } }
int main() { return static_cast<int>(legacy::u()) - 4; }
"#,
    ),
    (
        "client",
        "o",
        r#"
namespace legacy { enum class E { a = 4 };
<<E>>
}
namespace legacy { int u() { return static_cast<int>(a); } }
int main() { return static_cast<int>(legacy::u()) - 4; }
"#,
    ),
    (
        "nested_ns",
        "o",
        r#"
namespace legacy { enum class E { a = 4 };
<<E>>
namespace in { int u() { return static_cast<int>(a); } } }
int main() { return legacy::in::u() - 4; }
"#,
    ),
    (
        "member_fn",
        "o o",
        r#"
namespace legacy { enum class E { a = 4 };
<<E>>
struct C { int u() { return static_cast<int>(a); } int v(); };
int C::v() { return static_cast<int>(a); } }
int main() { return legacy::C().u() - 4; }
"#,
    ),
    (
        "fn_template",
        "o o o o",
        r#"
namespace legacy { enum class E { a = 4 };
<<E>>
template<class T> int u(T) { return static_cast<int>(a); }
template<class T> struct D { static int w() { return static_cast<int>(a); } int m = static_cast<int>(a); };
template<class T, T V> struct N {};
template<class T> N<E, a> nn(T) { return {}; } }
int main() { legacy::nn(1); return legacy::u(1) - 4 + legacy::D<int>::w() - 4 + legacy::D<int>().m - 4; }
"#,
    ),
    (
        "tu_scope",
        "o o",
        r#"
enum class GE { a = 1 };
<<GE>>
int s2 = static_cast<int>(a);
int main() { return static_cast<int>(a) - 1; }
"#,
    ),
    (
        "ns_from_tu",
        "o",
        r#"
enum class GE { a = 1 };
<<GE>>
namespace n { int s2 = static_cast<int>(a); }
int main() { return n::s2 - 1; }
"#,
    ),
    (
        "ext_enum",
        "o",
        r#"
namespace ext { enum class X { a = 3 }; }
namespace l2 {
<<ext::X>>
int s3 = static_cast<int>(a); }
int main() { return l2::s3 - 3; }
"#,
    ),
    (
        "inline_ns",
        "o",
        r#"
namespace ext { enum class X { a = 3 }; }
namespace l5 { inline namespace v1 {
<<ext::X>>
}
int s6 = static_cast<int>(a); }
int main() { return l5::s6 - 3; }
"#,
    ),
    (
        "block",
        "o",
        r#"
namespace ext { enum class X { a = 3 }; }
int fb() {
<<ext::X>>
return static_cast<int>(a); }
int main() { return fb() - 3; }
"#,
    ),
    (
        "block_nested",
        "o o o",
        r#"
namespace ext { enum class X { a = 3 }; }
int fb() {
<<ext::X>>
{ auto l = [] { return a; }; if (a == l()) return static_cast<int>(a); } return 0; }
int main() { return fb() - 3; }
"#,
    ),
    (
        "block_template",
        "o",
        r#"
namespace ext { enum class X { a = 3 }; }
template<class T> int fb(T) {
<<ext::X>>
return static_cast<int>(a); }
int main() { return fb(1) - 3; }
"#,
    ),
    (
        "class_scope_enum",
        "o",
        r#"
struct S { enum class E { a = 4 }; };
namespace legacy {
<<S::E>>
int u() { return static_cast<int>(a); } }
int main() { return legacy::u() - 4; }
"#,
    ),
    (
        "class_scope_plain_enum",
        "o",
        r#"
struct S { enum E { a = 4 }; };
namespace legacy {
<<S::E>>
int u() { return static_cast<int>(a); } }
int main() { return legacy::u() - 4; }
"#,
    ),
    (
        "extern_c",
        "o",
        r#"
namespace legacy { enum class E { a = 4 };
extern "C++" {
<<E>>
}
int u() { return static_cast<int>(a); } }
int main() { return legacy::u() - 4; }
"#,
    ),
    (
        "alias_enum",
        "o",
        r#"
namespace ext { enum class X { a = 3 }; }
using Al = ext::X;
namespace l2 {
<<Al>>
int s3 = static_cast<int>(a); }
int main() { return l2::s3 - 3; }
"#,
    ),
    (
        "chained",
        "o",
        r#"
namespace ext { enum class X { a = 3 }; }
namespace p {
<<ext::X>>
}
namespace q { using p::a; int s = static_cast<int>(a); }
int main() { return q::s - 3; }
"#,
    ),
    (
        "switch_init_dflt",
        "o o o - o o",
        r#"
namespace legacy { enum class E { a = 4, b };
<<E>>
int f(E e = a) { switch (e) { case a: return 0; default: return 1; } }
static_assert(a == E::a);
constexpr auto z = a; int arr[static_cast<int>(a)]; }
int main() { return legacy::f(); }
"#,
    ),
    (
        "q_qualified",
        "q",
        r#"
namespace legacy { enum class E { a = 4 };
<<E>>
}
int main() { return static_cast<int>(legacy::a) - 4; }
"#,
    ),
    (
        "q_udir",
        "o",
        r#"
namespace ext { enum class X { a = 3 }; }
namespace l2 {
<<ext::X>>
}
namespace l3 { using namespace l2; int s = static_cast<int>(a); }
int main() { return l3::s - 3; }
"#,
    ),
    (
        "q_udir_block",
        "o",
        r#"
namespace ext { enum class X { a = 3 }; }
namespace l2 {
<<ext::X>>
}
int f() { using namespace l2; return static_cast<int>(a); }
int main() { return f() - 3; }
"#,
    ),
    (
        "q_anon",
        "o",
        r#"
namespace ext { enum class X { a = 3 }; }
namespace l4 { namespace {
<<ext::X>>
}
int s = static_cast<int>(a); }
int main() { return l4::s - 3; }
"#,
    ),
    (
        "q_plain",
        "o+o",
        r#"
namespace legacy { enum E { a = 4 };
<<E>>
int u() { return static_cast<int>(a); } }
int main() { return legacy::u() - 4; }
"#,
    ),
    (
        "q_plain_ext",
        "o",
        r#"
namespace ext { enum X { a = 3 }; }
namespace l2 {
<<ext::X>>
int s = static_cast<int>(a); }
int main() { return l2::s - 3; }
"#,
    ),
    (
        "q_plain_block",
        "o",
        r#"
namespace ext { enum X { a = 3 }; }
int fb() {
<<ext::X>>
return static_cast<int>(a); }
int main() { return fb() - 3; }
"#,
    ),
    (
        "r_after_use",
        "o",
        r#"
namespace o { enum class E { a = 9 }; }
int a = 0;
namespace legacy { enum class E { a = 4 };
int u() { return static_cast<int>(a); }
<<E>>
}
int main() { return legacy::u(); }
"#,
    ),
    (
        "r_hidden_inner",
        "o - - - -",
        r#"
namespace legacy { enum class E { a = 4 };
<<E>>
namespace in { constexpr int a = 0; int u() { return static_cast<int>(a); } }
int w() { int a = 0; return static_cast<int>(a); }
int x(int a) { return static_cast<int>(a); }
struct S { static constexpr int a = 0; int m() { return static_cast<int>(a); } };
template<int a> int t() { return static_cast<int>(a); } }
int main() { return legacy::in::u() + legacy::w() + legacy::x(0) + legacy::S().m() + legacy::t<0>(); }
"#,
    ),
    (
        "r_hidden_later_inner",
        "o o",
        r#"
namespace legacy { enum class E { a = 4 };
<<E>>
namespace in { int u() { return static_cast<int>(a); } constexpr int a = 0; int v() { return static_cast<int>(a); } } }
int main() { return legacy::in::u() - 4 + legacy::in::v(); }
"#,
    ),
    (
        "r_two_enums_udir",
        "-",
        r#"
enum class E1 { a = 1 }; enum class E2 { a = 2 };
namespace p {
<<E1>>
}
namespace q {
<<E2>>
}
namespace r { using namespace p; using namespace q; int s = static_cast<int>(a); }
int main() { return 0; }
"#,
    ),
    (
        "r_two_enums_direct",
        "o",
        r#"
enum class E1 { a = 1 }; enum class E2 { a = 2 };
namespace p {
<<E1>>
<<E2>>
int s = static_cast<int>(a); }
int main() { return 0; }
"#,
    ),
    (
        "r_two_enums_inline",
        "-",
        r#"
enum class E1 { a = 1 }; enum class E2 { a = 2 };
namespace p {
<<E1>>
inline namespace v {
<<E2>>
}
int s = static_cast<int>(a); }
int main() { return 0; }
"#,
    ),
    (
        "r_same_enum_two_paths",
        "o",
        r#"
enum class E1 { a = 1 };
namespace p {
<<E1>>
}
namespace q {
<<E1>>
using namespace p; int s = static_cast<int>(a); }
int main() { return q::s - 1; }
"#,
    ),
    (
        "r_same_enum_inline_two",
        "o+o",
        r#"
enum class E1 { a = 1 };
namespace q {
<<E1>>
inline namespace v {
<<E1>>
}
int s = static_cast<int>(a); }
int main() { return q::s - 1; }
"#,
    ),
    (
        "r_real_member_before",
        "o",
        r#"
enum class E1 { a = 1 };
namespace p { constexpr int a = 0;
<<E1>>
int s = static_cast<int>(a); }
int main() { return 0; }
"#,
    ),
    (
        "r_real_member_after",
        "incomplete",
        r#"
enum class E1 { a = 1 };
namespace p {
<<E1>>
constexpr int a = 0;
int s = static_cast<int>(a); }
int main() { return 0; }
"#,
    ),
    (
        "r_real_member_fn",
        "o",
        r#"
enum class E1 { a = 1 };
namespace p {
<<E1>>
struct a {};
int s = static_cast<int>(a); struct a t; }
int main() { return 0; }
"#,
    ),
    (
        "r_class_member",
        "- - -",
        r#"
namespace n { enum class E { a = 4 }; }
struct S {
<<n::E>>
int f() { return static_cast<int>(a); } static int g(); };
int S::g() { return static_cast<int>(a); }
struct T : S { int h() { return static_cast<int>(a); } };
int main() { return S().f() + S::g() + T().h() - 12; }
"#,
    ),
    (
        "r_class_template_member",
        "-",
        r#"
namespace n { enum class E { a = 4 }; }
template<class U> struct S {
<<n::E>>
int f() { return static_cast<int>(a); } };
int main() { return S<int>().f() - 4; }
"#,
    ),
    (
        "r_tmpl_def_context",
        "o o",
        r#"
constexpr int a = 7;
namespace legacy { enum class E { a = 4 };
template<class T> int u(T) { return static_cast<int>(a); }
<<E>>
template<class T> int v(T) { return static_cast<int>(a); } }
int main() { return legacy::u(1) - 7 + legacy::v(1) - 4; }
"#,
    ),
    (
        "r_redeclared",
        "o o",
        r#"
namespace legacy { enum class E { a = 4 };
<<E>>
int u() { return static_cast<int>(a); } }
namespace legacy {
<<E>>
int v() { return static_cast<int>(a); } }
int main() { return legacy::u() - 4 + legacy::v() - 4; }
"#,
    ),
    (
        "r_block_udir",
        "o",
        r#"
enum class E1 { a = 1 };
namespace p {
<<E1>>
}
int f() { using namespace p;
<<E1>>
return static_cast<int>(a); }
int main() { return f() - 1; }
"#,
    ),
    (
        "r_dependent_enum",
        "o",
        r#"
template<class T> struct D { enum class E { a = 4 }; };
namespace legacy {
<<D<int>::E>>
int u() { return static_cast<int>(a); } }
int main() { return legacy::u() - 4; }
"#,
    ),
];
