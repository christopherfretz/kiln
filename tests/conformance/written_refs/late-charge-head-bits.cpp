// Late charges reach the readers of a head bit (WP-5121 with WP-5106,
// spec/ast.md §18.14.11). A namespace-scope variable `vN` whose
// initializer makes a failed deduction is published clear but pending on
// that `Deduction` key; a later call after a declaration that ADL now finds
// diverges the key, a late charge. A class template's default template
// argument that reads `vN` (`HN`), and a partial specialization whose
// template-argument list reads it (`PN`, which decides the pattern
// `PN<char>` is instantiated from), are head parts that ended clear while
// they waited on it, and so is an explicit specialization whose argument
// list reads it (`EN`, which decides what `EN<IC<long, 1>>` denotes): the
// head bits their miss would set are pending on the same charge, so the
// readers that form those names (`XHN`, `XPN`, `XEN`) are
// charged at the end of the unit, whether they read the bit before the
// late charge (`*1`) or after it (`*2`). In the clean world the key never
// diverges and the same readers stay certified in both orders (`*3`,
// `*4`).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: late-charge-head-bits.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <bool B, class U = void> struct EI {};
template <class U> struct EI<true, U> { using type = U; };

// Charged world, readers before the late charge.
namespace n1 { struct Tag {}; }
template <class T> auto p1(T t) -> decltype(f1(t), 0) { return 0; }
constexpr long p1(...) { return 1; }
constexpr long v1 = p1(n1::Tag{});
template <class T, long N = v1> struct H1 { using type = IC<long, N>; };
template <class T, class = void> struct P1 { using type = IC<long, 0>; };
template <class T> struct P1<T, typename EI<v1 + 0 * sizeof(T) == 1>::type> {
  using type = IC<long, 1>;
};
template <class T> using XH1 = typename H1<T>::type;
template <class T> using XP1 = typename P1<T>::type;
template <class T> struct E1 { using type = IC<long, 0>; };
template <> struct E1<IC<long, v1>> { using type = IC<long, 1>; };
template <class T> using XE1 = typename E1<T>::type;
using h1 = XH1<char>;
using q1 = XP1<char>;
using e1 = XE1<IC<long, 1>>;
namespace n1 { int f1(Tag); }
long x1 = p1(n1::Tag{});

// Charged world, readers after the late charge.
namespace n2 { struct Tag {}; }
template <class T> auto p2(T t) -> decltype(f2(t), 0) { return 0; }
constexpr long p2(...) { return 1; }
constexpr long v2 = p2(n2::Tag{});
template <class T, long N = v2> struct H2 { using type = IC<long, N>; };
template <class T, class = void> struct P2 { using type = IC<long, 0>; };
template <class T> struct P2<T, typename EI<v2 + 0 * sizeof(T) == 1>::type> {
  using type = IC<long, 1>;
};
template <class T> using XH2 = typename H2<T>::type;
template <class T> using XP2 = typename P2<T>::type;
template <class T> struct E2 { using type = IC<long, 0>; };
template <> struct E2<IC<long, v2>> { using type = IC<long, 1>; };
template <class T> using XE2 = typename E2<T>::type;
namespace n2 { int f2(Tag); }
long x2 = p2(n2::Tag{});
using h2 = XH2<char>;
using q2 = XP2<char>;
using e2 = XE2<IC<long, 1>>;

// Clean world, readers before the second call.
namespace n3 { struct Tag {}; }
template <class T> auto p3(T t) -> decltype(f3(t), 0) { return 0; }
constexpr long p3(...) { return 1; }
constexpr long v3 = p3(n3::Tag{});
template <class T, long N = v3> struct H3 { using type = IC<long, N>; };
template <class T, class = void> struct P3 { using type = IC<long, 0>; };
template <class T> struct P3<T, typename EI<v3 + 0 * sizeof(T) == 1>::type> {
  using type = IC<long, 1>;
};
template <class T> using XH3 = typename H3<T>::type;
template <class T> using XP3 = typename P3<T>::type;
template <class T> struct E3 { using type = IC<long, 0>; };
template <> struct E3<IC<long, v3>> { using type = IC<long, 1>; };
template <class T> using XE3 = typename E3<T>::type;
using h3 = XH3<char>;
using q3 = XP3<char>;
using e3 = XE3<IC<long, 1>>;
long x3 = p3(n3::Tag{});

// Clean world, readers after the second call.
namespace n4 { struct Tag {}; }
template <class T> auto p4(T t) -> decltype(f4(t), 0) { return 0; }
constexpr long p4(...) { return 1; }
constexpr long v4 = p4(n4::Tag{});
template <class T, long N = v4> struct H4 { using type = IC<long, N>; };
template <class T, class = void> struct P4 { using type = IC<long, 0>; };
template <class T> struct P4<T, typename EI<v4 + 0 * sizeof(T) == 1>::type> {
  using type = IC<long, 1>;
};
template <class T> using XH4 = typename H4<T>::type;
template <class T> using XP4 = typename P4<T>::type;
template <class T> struct E4 { using type = IC<long, 0>; };
template <> struct E4<IC<long, v4>> { using type = IC<long, 1>; };
template <class T> using XE4 = typename E4<T>::type;
long x4 = p4(n4::Tag{});
using h4 = XH4<char>;
using q4 = XP4<char>;
using e4 = XE4<IC<long, 1>>;
