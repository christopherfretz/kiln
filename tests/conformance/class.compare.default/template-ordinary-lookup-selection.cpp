// [class.compare.default]/1, [over.match.best]: an operator that
// unqualified lookup finds at the `= default` of a class template's
// defaulted comparison takes part in overload resolution beside the ones
// argument-dependent lookup finds. The non-template `n::operator==`
// (false) is better than the global template (true): 50. It was missing,
// and the global template was selected without a diagnostic (WP-5557).
//@ expect: compile-ok
//@ std: c++20

// The template is in the operator's namespace.
namespace f01 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; }
template <class T> struct L { T m; bool operator==(const L&) const = default; }; }
static_assert((n::L<E>{} == n::L<E>{} ? 7 : 50) == 50);
}

// Through a using-declaration.
namespace f02 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace p { using n::operator==; template <class T> struct L { T m; bool operator==(const L&) const = default; }; }
static_assert((p::L<E>{} == p::L<E>{} ? 7 : 50) == 50);
}

// Through a using-directive.
namespace f03 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace p { using namespace n; template <class T> struct L { T m; bool operator==(const L&) const = default; }; }
static_assert((p::L<E>{} == p::L<E>{} ? 7 : 50) == 50);
}

// A using-directive after the template is not seen.
namespace f04 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace p { template <class T> struct L { T m; bool operator==(const L&) const = default; }; using namespace n; }
static_assert((p::L<E>{} == p::L<E>{} ? 7 : 50) == 7);
}

// The friend form.
namespace f05 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace p { using namespace n; template <class T> struct L { T m; friend bool operator==(const L&, const L&) = default; }; }
static_assert((p::L<E>{} == p::L<E>{} ? 7 : 50) == 50);
}

// An operator declared after the template is not found.
namespace e05 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace q { template <class T> struct L { T m; bool operator==(const L&) const = default; };
constexpr bool operator==(const E&, const E&) { return false; } }
static_assert((q::L<E>{} == q::L<E>{} ? 7 : 50) == 7);
}

// The operator is hidden by a nearer one.
namespace e07 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; }
namespace h { struct Z {}; constexpr bool operator==(Z, Z) { return true; }
template <class T> struct L { T m; bool operator==(const L&) const = default; }; } }
static_assert((n::h::L<E>{} == n::h::L<E>{} ? 7 : 50) == 7);
}

// A member class of a class template.
namespace h01 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct S { struct L { T m; bool operator==(const L&) const = default; }; }; }
static_assert((n::S<E>::L{} == n::S<E>::L{} ? 7 : 50) == 50);
}

// A member class template: the pattern is an instantiated member.
namespace h02 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct S { template <class U> struct L { T m; U u; bool operator==(const L&) const = default; }; }; }
static_assert((n::S<E>::L<int>{} == n::S<E>::L<int>{} ? 7 : 50) == 50);
}

// Three levels.
namespace h03 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct S { template <class U> struct M { template <class V> struct L { T m; U u; V v; bool operator==(const L&) const = default; }; }; }; }
static_assert((n::S<E>::M<int>::L<char>{} == n::S<E>::M<int>::L<char>{} ? 7 : 50) == 50);
}

// The friend form of a member class template.
namespace h04 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct S { template <class U> struct L { T m; U u; friend bool operator==(const L&, const L&) = default; }; }; }
static_assert((n::S<E>::L<int>{} == n::S<E>::L<int>{} ? 7 : 50) == 50);
}

// A member class defined outside its class.
namespace h05 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct S { struct L; }; template <class T> struct S<T>::L { T m; bool operator==(const L&) const = default; }; }
static_assert((n::S<E>::L{} == n::S<E>::L{} ? 7 : 50) == 50);
}

// A member class template defined outside its class.
namespace h06 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct S { template <class U> struct L; }; template <class T> template <class U> struct S<T>::L { T m; U u; bool operator==(const L&) const = default; }; }
static_assert((n::S<E>::L<int>{} == n::S<E>::L<int>{} ? 7 : 50) == 50);
}

// A partial specialization.
namespace i01 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct L; template <class T> struct L<T*> { T m; bool operator==(const L&) const = default; }; }
static_assert((n::L<E*>{} == n::L<E*>{} ? 7 : 50) == 50);
}

// An explicit specialization.
namespace i02 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct L; template <> struct L<E> { E m; bool operator==(const L&) const = default; }; }
static_assert((n::L<E>{} == n::L<E>{} ? 7 : 50) == 50);
}

// The operator is declared between the primary template and the partial
// specialization: each uses its own lookup.
namespace i03 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { template <class T> struct L { T m; bool operator==(const L&) const = default; };
constexpr bool operator==(const E&, const E&) { return false; }
template <class T> struct L<T*> { T m; bool operator==(const L&) const = default; }; }
static_assert((n::L<E*>{} == n::L<E*>{} && !(n::L<E>{} == n::L<E>{}) ? 1 : (n::L<E*>{} == n::L<E*>{} ? 7 : 50)) == 50);
}

// A partial specialization of a member template.
namespace i04 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct S { template <class U> struct L; template <class U> struct L<U*> { T m; U u; bool operator==(const L&) const = default; }; }; }
static_assert((n::S<E>::L<int*>{} == n::S<E>::L<int*>{} ? 7 : 50) == 50);
}

// An explicit instantiation.
namespace i05 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct L { T m; bool operator==(const L&) const = default; }; template struct L<E>; }
static_assert((n::L<E>{} == n::L<E>{} ? 7 : 50) == 50);
}

// The implicit exception specification follows the selection.
namespace k05 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) noexcept { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; }
template <class T> struct L { T m; bool operator==(const L&) const = default; }; }
static_assert((noexcept(n::L<E>{} == n::L<E>{}) ? 7 : 50) == 50);
}

// Several instantiations of one function template.
namespace l01 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template <class T> constexpr int f(int k) { using namespace n; struct L { E e; T t; bool operator==(const L&) const = default; }; return L{} == L{} ? k : 5; }
static_assert((f<int>(1) + f<char>(1) + f<long>(1)) == 15);
}

// One defaulted comparison instantiated from another: each uses its own
// lookup.
namespace l02 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct A { T m; bool operator==(const A&) const = default; }; }
namespace z { template <class T> struct B { T m; bool operator==(const B&) const = default; }; }
static_assert(((z::B<n::A<E>>{} == z::B<n::A<E>>{} ? 7 : 50) + (z::B<E>{} == z::B<E>{} ? 7 : 50)) == 57);
}

// A constrained comparison.
namespace l03 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct L { T m; bool operator==(const L&) const requires (sizeof(T) > 1) = default; }; }
static_assert((n::L<E>{} == n::L<E>{} ? 7 : 50) == 50);
}

// A better overload declared after the template is not seen.
namespace l06 {
struct E { int v; };
template <class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
namespace n { template <class T> struct L { T m; auto operator<=>(const L&) const = delete; friend bool operator==(const L&, const L&) = default; }; }
namespace n { constexpr bool operator==(const E&, E&) { return true; } }
static_assert((n::L<E>{} == n::L<E>{} ? 7 : 50) == 50);
}
