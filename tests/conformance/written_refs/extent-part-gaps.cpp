// Known gaps, pinned open (WP-5105, spec/ast.md §18.14.11): the read scope a
// written declaration part runs under (a default argument, an enumerator's
// value, a templated function's body (its ctor-initializers included), a
// default member initializer, a class template's member enumeration) and a
// variable's initialization records the classes it reads, but not a partial selection it does not record nor an
// unproved `noexcept` it evaluates. Only a tag head's attributes and an
// enum-base also run under an extent, which sees both. So each key below
// stays complete (`unaccounted=0`) although its value follows the unproved
// `noexcept(W<long>())`: 16 or 8 (8 or 4 for the size of E4). The two
// controls at the end, an array bound and a class head's `alignas` reading
// the same selection, charge. The member and namespace-scope declaration
// extents (WP-5068, WP-5062) and body-extent compile-time evaluation
// accounting (WP-5098: `P5`, `P25`, `P30`) now hold every part below, so all
// rows charge; their comments name the read scope's own historical gap.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-part-gaps.refs

template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
template <class T, T V> struct IC { static constexpr T value = V; };
struct alignas(8) A8 { char c; };
struct alignas(16) A16 { char c; };

// 1. Known gaps (WP-5105): complete although the value flips.
// WP-5105: a non-template function's default argument.
constexpr int g1(int a = sizeof(Pick<noexcept(W<long>()), A8, A16>::type)) { return a; }
template <class T> using P1 = IC<int, g1() + 0 * sizeof(T)>;
using p1 = P1<int>;
// WP-5105: a function template's default argument.
template <class U> constexpr int g2(U, int a = sizeof(Pick<noexcept(W<long>()), A8, A16>::type)) {
  return a;
}
template <class T> using P2 = IC<int, g2(0) + 0 * sizeof(T)>;
using p2 = P2<int>;
// WP-5105: an enumerator's value.
enum E3 { e3 = sizeof(Pick<noexcept(W<long>()), A8, A16>::type) };
template <class T> using P3 = IC<int, e3 + 0 * sizeof(T)>;
using p3 = P3<int>;
// WP-5105: the size of an enumeration whose enumerator's value picks its
// underlying type.
enum E4 { e4 = sizeof(Pick<noexcept(W<long>()), A8, A16>::type) * 0x10000000 };
template <class T> using P4 = IC<int, sizeof(E4) + 0 * sizeof(T)>;
using p4 = P4<int>;
// WP-5105: a templated function's body (its ctor-initializers included):
// a function template's body.
template <class U> constexpr int f5() {
  return sizeof(Pick<noexcept(W<long>()), A8, A16>::type) + 0 * sizeof(U);
}
template <class T> using P5 = IC<int, f5<int>() + 0 * sizeof(T)>;
using p5 = P5<int>;
// WP-5105: a templated function's body: a class template's member function.
template <class U> struct B25 {
  static constexpr int f() { return sizeof(Pick<noexcept(W<long>()), A8, A16>::type); }
};
template <class T> using P25 = IC<int, B25<int>::f() + 0 * sizeof(T)>;
using p25 = P25<int>;
// WP-5105: a templated function's ctor-initializers: a class template's
// constructor.
template <class U> struct C30 {
  int m;
  constexpr C30() : m(sizeof(Pick<noexcept(W<long>()), A8, A16>::type)) {}
};
template <class T> using P30 = IC<int, C30<int>{}.m + 0 * sizeof(T)>;
using p30 = P30<int>;
// WP-5105: a class template's default member initializer.
template <class U> struct M6 { int m = sizeof(Pick<noexcept(W<long>()), A8, A16>::type); };
template <class T> using P6 = IC<int, M6<int>{}.m + 0 * sizeof(T)>;
using p6 = P6<int>;
// WP-5105: a non-template class's default member initializer that evaluates
// the unproved `noexcept` directly.
struct M7 { int m = noexcept(W<long>()) ? 8 : 16; };
template <class T> using P7 = IC<int, M7{}.m + 0 * sizeof(T)>;
using p7 = P7<int>;
// WP-5105: a class template's member enumeration.
template <class U> struct H8 { enum E { e = sizeof(Pick<noexcept(W<long>()), A8, A16>::type) }; };
template <class T> using P8 = IC<int, H8<int>::e + 0 * sizeof(T)>;
using p8 = P8<int>;
// WP-5105: a default argument that evaluates the unproved `noexcept`
// directly.
constexpr int g9(int a = noexcept(W<long>()) ? 8 : 16) { return a; }
template <class T> using P9 = IC<int, g9() + 0 * sizeof(T)>;
using p9 = P9<int>;
// WP-5105: a variable's initialization.
constexpr int v10 = sizeof(Pick<noexcept(W<long>()), A8, A16>::type);
template <class T> using P10 = IC<int, v10 + 0 * sizeof(T)>;
using p10 = P10<int>;
// WP-5105: a class head's alignment read through that variable.
struct alignas(v10) K11 { char c; };
template <class T> using P11 = IC<int, sizeof(K11) + 0 * sizeof(T)>;
using p11 = P11<int>;
// WP-5105: a variable's initialization that evaluates the unproved
// `noexcept` directly.
constexpr bool v12 = noexcept(W<long>());
template <class T> using P12 = IC<int, (v12 ? 8 : 16) + 0 * sizeof(T)>;
using p12 = P12<int>;

// 2. Controls: an array bound and a class head's requested alignment read
// the same selection and charge (`unaccounted=1`).
struct K15 { char a[sizeof(Pick<noexcept(W<long>()), A8, A16>::type)]; };
template <class T> using P15 = IC<int, sizeof(K15) + 0 * sizeof(T)>;
using p15 = P15<int>;
struct alignas(Pick<noexcept(W<long>()), A8, A16>::type) K16 { char c; };
template <class T> using P16 = IC<int, sizeof(K16) + 0 * sizeof(T)>;
using p16 = P16<int>;
