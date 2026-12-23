// [class.compare.secondary]/2: a class template's defaulted `!=` whose
// `==` is a non-member template that only unqualified lookup finds
// (WP-5557). clang 19 and 22 accept it. The same test at level 19 is
// template-ordinary-lookup-nonmember-eq-19.cpp.
//@ expect: compile-ok
//@ std: c++20
//@ args: -fclang-compat=22
//@ skip(clang): -fclang-compat is kiln's option

// A forward-declared `==` template.
namespace c06 {
namespace e { template <class T> struct L; }
template <class T> constexpr bool operator==(const e::L<T>&, const e::L<T>&);
namespace e { template <class T> struct L { T m; bool operator!=(const L&) const = default; }; }
template <class T> constexpr bool operator==(const e::L<T>&, const e::L<T>&) { return false; }
static_assert((e::L<int>{} != e::L<int>{} ? 7 : 50) == 7);
}
