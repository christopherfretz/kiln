// [class.compare.default]/1, [temp.dep.candidate]: the operators the
// subobject comparisons of a class template's defaulted comparison use are
// the ones unqualified lookup finds at the `= default` in the template,
// and those argument-dependent lookup finds at the instantiation. Reduced
// from real code: only the second was done, and valid code was rejected
// with "invalid operands to binary expression" (WP-5557).
//@ expect: compile-ok
//@ std: c++20

// A member whose operator is in an enclosing namespace that is not associated.
namespace a01 {
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L { e::E m; bool operator==(const L&) const = default; };
static_assert((L<int>{} == L<int>{} ? 7 : 50) == 7);
}

// The same with a dependent member type.
namespace a02 {
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L { T m; bool operator==(const L&) const = default; };
static_assert((L<e::E>{} == L<e::E>{} ? 7 : 50) == 7);
}

// The friend form.
namespace a03 {
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L { e::E m; friend bool operator==(const L&, const L&) = default; };
static_assert((L<int>{} == L<int>{} ? 7 : 50) == 7);
}

// The friend form, dependent.
namespace a04 {
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L { T m; friend bool operator==(const L&, const L&) = default; };
static_assert((L<e::E>{} == L<e::E>{} ? 7 : 50) == 7);
}

// Not a template.
namespace a05 {
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
struct L { e::E m; bool operator==(const L&) const = default; };
static_assert((L{} == L{} ? 7 : 50) == 7);
}

// An operator found by argument-dependent lookup only.
namespace a06 {
namespace f { struct F { int v; }; constexpr bool operator==(F, F) { return true; } }
template <class T> struct L { f::F m; bool operator==(const L&) const = default; };
static_assert((L<int>{} == L<int>{} ? 7 : 50) == 7);
}

// A base class subobject.
namespace d01 {
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L : e::E { bool operator==(const L&) const = default; };
static_assert((L<int>{} == L<int>{} ? 7 : 50) == 7);
}

// A dependent base class.
namespace d02 {
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L : T { bool operator==(const L&) const = default; };
static_assert((L<e::E>{} == L<e::E>{} ? 7 : 50) == 7);
}

// An array member.
namespace d03 {
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L { T m[3]; bool operator==(const L&) const = default; };
static_assert((L<e::E>{} == L<e::E>{} ? 7 : 50) == 7);
}

// An array of arrays.
namespace d04 {
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L { e::E m[2][3]; bool operator==(const L&) const = default; };
static_assert((L<int>{} == L<int>{} ? 7 : 50) == 7);
}

// The operator is in an enclosing namespace of the template.
namespace e01 {
namespace e { struct E { int v; }; }
namespace o { constexpr bool operator==(e::E, e::E) { return true; }
namespace i { template <class T> struct L { T m; bool operator==(const L&) const = default; }; } }
static_assert((o::i::L<e::E>{} == o::i::L<e::E>{} ? 7 : 50) == 7);
}

// The operator is a function template.
namespace l04 {
namespace e { template <class T> struct E { T v; }; }
template <class T> constexpr bool operator==(e::E<T>, e::E<T>) { return true; }
template <class T> struct L { e::E<T> m; bool operator==(const L&) const = default; };
static_assert((L<int>{} == L<int>{} ? 7 : 50) == 7);
}

// An operator declared after the template, found by argument-dependent
// lookup at the instantiation.
namespace l07 {
namespace e { struct E { int v; }; }
struct Q {}; constexpr bool operator==(Q, Q) { return true; }
template <class T> struct L { T m; bool operator==(const L&) const = default; };
namespace e { constexpr bool operator==(E, E) { return true; } }
static_assert((L<e::E>{} == L<e::E>{} ? 7 : 50) == 7);
}

// In a requires-expression.
namespace k01 {
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E a, e::E b) { return true; }
template <class T> struct L { T m; bool operator==(const L&) const = default; };
template <class T> concept C = requires(T a) { a == a; };
static_assert((C<L<e::E>> ? 7 : 50) == 7);
}

// An operator declared after the template that only unqualified lookup
// would find is not found: the comparison is deleted, not an error.
namespace k03 {
namespace e { struct E { int v; }; }
template <class T> struct L { T m; bool operator==(const L&) const = default; };
constexpr bool operator==(e::E, e::E) { return true; }
template <class T> concept C = requires(T a) { a == a; };
static_assert((C<L<e::E>> ? 7 : 50) == 50);
}

// The same for the friend form, and for an operator hidden by a nearer one.
namespace e04 {
namespace e { struct E { int v; }; }
template <class T> struct L { T m; friend bool operator==(const L&, const L&) = default; };
constexpr bool operator==(e::E, e::E) { return true; }
template <class T> concept C = requires(T a) { a == a; };
static_assert(!C<L<e::E>>);
}
namespace e06 {
namespace e { struct E { int v; }; }
constexpr bool operator==(e::E, e::E) { return true; }
namespace h {
struct Z {};
constexpr bool operator==(Z, Z) { return true; }
template <class T> struct L { T m; bool operator==(const L&) const = default; };
}
template <class T> concept C = requires(T a) { a == a; };
static_assert(!C<h::L<e::E>> && C<h::L<h::Z>>);
}
