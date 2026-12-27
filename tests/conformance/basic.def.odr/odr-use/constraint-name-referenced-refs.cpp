// The declarations of constraint-name-referenced.cpp: each function named only
// in a constraint or a decltype is `not-used` there and has its
// written-reference row here (spec/ast.md §29.6.7, WP-5599).
//@ written-refs: constraint-name-referenced-refs.refs
//@ args: -w
//@ std: c++20
constexpr bool clause() { return true; }
constexpr bool uncalled() { return true; }
constexpr bool in_concept() { return true; }
constexpr bool nested() { return true; }
constexpr bool in_decltype() { return true; }
constexpr bool in_noexcept() { return true; }
template <class T> requires (clause()) void f() {}
template <class T> requires (uncalled()) void g() {}
template <class T> concept C = in_concept();
template <class T> requires requires { requires nested(); } void h() {}
decltype(in_decltype()) d;
void n() noexcept(in_noexcept());
void user() { f<int>(); h<int>(); static_assert(C<int>); }
