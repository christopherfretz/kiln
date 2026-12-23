// spec/ast.md §29.6.7: `not-used` is not "unreferenced". A function named
// only in a requires-clause, a concept definition, a nested requirement or a
// decltype is not odr-used, but the program needs its definition, and its
// written-reference row (constraint-name-referenced-refs.cpp, the same
// declarations) says that it is named. One named in a
// noexcept-specifier is used. clang 19 marks `clause` used, since a template
// with the clause is called, and `uncalled` only referenced; clang 22 marks
// both only referenced (WP-5599).
//@ odr-uses: constraint-name-referenced.odr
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
