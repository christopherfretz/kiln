// [class.compare.default]/1, [basic.lookup.unqual]: the defaulted
// comparison of a local class in a template uses the operators the
// enclosing block's using-directives, using-declarations and function
// declarations bring in, as outside a template: `n::operator==` (false)
// is better than the global template (true), 50. Reduced from real code:
// the global template was selected without a diagnostic (WP-5557).
//@ expect: compile-ok
//@ std: c++20
#include "../cmp.categories/Inputs/compare.h"

// A using-directive in a function template.
namespace g01 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f() { using namespace n; struct L { E e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }
static_assert((f<int>()) == 50);
}

// A using-declaration.
namespace g02 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f() { using n::operator==; struct L { E e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }
static_assert((f<int>()) == 50);
}

// Not a template.
namespace g03 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
constexpr int f() { using namespace n; struct L { E e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }
static_assert((f()) == 50);
}

// A dependent member.
namespace g04 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f() { using namespace n; struct L { T e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }
static_assert((f<E>()) == 50);
}

// In a generic lambda of a function template (clang; GCC selects the
// global template).
namespace g05 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f() { using namespace n; auto g = [](auto x) { struct L { E e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }; return g(1); }
static_assert((f<int>()) == 50);
}

// In a lambda of a function template.
namespace g06 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f() { using namespace n; auto g = [] { struct L { E e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }; return g(); }
static_assert((f<int>()) == 50);
}

// In a generic lambda of a function (GCC as above).
namespace g07 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
constexpr int f() { using namespace n; auto g = [](auto x) { struct L { E e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }; return g(1); }
static_assert((f()) == 50);
}

// In a member function of a class template.
namespace g08 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> struct S { constexpr int f() const { using namespace n; struct L { E e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; } };
static_assert((S<int>{}.f()) == 50);
}

// In a member function template of a class template.
namespace g09 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> struct S { template <class U> constexpr int f() const { using namespace n; struct L { T e; U u; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; } };
static_assert((S<E>{}.f<int>()) == 50);
}

// In a lambda of an alias template.
namespace g10 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> using A = decltype([] { using namespace n; struct L { E e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; });
static_assert((A<int>{}()) == 50);
}

// In the initializer of a variable template.
namespace g11 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int v = [] { using namespace n; struct L { E e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }();
static_assert((v<int>) == 50);
}

// In a default member initializer.
namespace g12 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> struct S { int x = [] { using namespace n; struct L { E e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }(); };
static_assert((S<int>{}.x) == 50);
}

// A member class of a local class.
namespace g15 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f() { using namespace n; struct O { struct L { T e; bool operator==(const L&) const = default; }; }; return typename O::L{} == typename O::L{} ? 7 : 50; }
static_assert((f<E>()) == 50);
}

// Beside a deleted `<=>`.
namespace g16 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f() { using namespace n; struct L { T e; auto operator<=>(const L&) const = delete; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }
static_assert((f<E>()) == 50);
}

// The directive is in an inner block: seen by the class there (else 7),
// not by the class after it (else 51).
namespace g17 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f() { { using namespace n; struct L { T e; bool operator==(const L&) const = default; }; if (!(L{} == L{})) return 50; } struct M { T e; bool operator==(const M&) const = default; }; return M{} == M{} ? 7 : 51; }
static_assert((f<E>()) == 50);
}

// The directive is at the use, not at the class.
namespace g18 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f() { struct M { T e; bool operator==(const M&) const = default; }; { using namespace n; return M{} == M{} ? 7 : 50; } }
static_assert((f<E>()) == 7);
}

// The implicit `operator==` of a defaulted `<=>` uses the instantiation's
// own declaration of the operator declared in the function's block.
namespace g19 {
namespace e { struct E { int v; }; template <class X> constexpr bool operator==(const X&, const X&) { return true; } }
constexpr std::strong_ordering operator<=>(const e::E&, const e::E&) { return std::strong_ordering::equal; }
constexpr bool operator==(const e::E&, const e::E&) { return false; }
template <class T> constexpr bool f() {
  constexpr bool operator==(const T&, const T&);
  struct L { T m; constexpr std::strong_ordering operator<=>(const L&) const = default; };
  return L{} == L{};
}
static_assert((f<e::E>() ? 7 : 50) == 50);
}
