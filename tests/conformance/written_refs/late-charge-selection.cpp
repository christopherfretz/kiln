// Late charges reach the readers of rule S's selection facts (WP-5121
// with WP-5142, spec/ast.md §18.14.11). As in late-charge-head-bits.cpp, a
// namespace-scope variable `vN` whose initializer makes a failed deduction
// is published clear but pending on that `Deduction` key, and a later call
// after a declaration that ADL now finds diverges the key, a late charge.
// Head parts that read `vN` end clear while they wait on it: an explicit
// specialization of a class template (`SAN`), an explicit specialization of
// a member (`SBN<...>::s`), a partial specialization whose head decides the
// pattern `SCN<char>` is instantiated from, and an out-of-line member
// definition whose qualifier it chooses (`SDN<...>::f`). The selection bit
// or mark their miss would set is pending on the same charge, so a reader
// that reads the fact without forming the template's name after the head
// (`YAN` completes a class named before the explicit specialization, `YBN`
// uses a member of a class completed before it, `YCN` uses a member of a
// specialization completed before, `YDN` asks for a member function's
// definition of the class that does not receive it) is charged at the end
// of the unit, whether it read the fact before the late charge (`*1`) or
// after it (`*2`). In the clean world the key never diverges and the same
// readers stay certified in both orders (`*3`, `*4`).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: late-charge-selection.refs

#pragma clang diagnostic ignored "-Wundefined-inline"
template <class T, T V> struct IC { static constexpr T value = V; };
template <bool B, class U = void> struct EI {};
template <class U> struct EI<true, U> { using type = U; };
template <class T> concept HasF = requires { typename IC<long, T::f()>; };

// Charged world, readers before the late charge.
namespace n1 { struct Tag {}; }
template <class T> auto p1(T t) -> decltype(f1(t), 0) { return 0; }
constexpr long p1(...) { return 1; }
constexpr long v1 = p1(n1::Tag{});
template <class T> struct SA1 { static constexpr long f() { return 0; } };
using sa1m = SA1<IC<long, 0>>;
template <> struct SA1<IC<long, v1>> { static constexpr long f() { return 1; } };
template <class T> using YA1 = IC<long, T::f()>;
template <class T> struct SB1 { static const long s; };
template <class T> constexpr long SB1<T>::s = 0;
constexpr int sb1z = sizeof(SB1<IC<long, 0>>);
template <> constexpr long SB1<IC<long, v1>>::s = 1;
template <const long &R> using YB1 = IC<long, R>;
template <class T, class = void> struct SC1 { struct In { static constexpr long val = 0; }; };
template <class T> struct SC1<T, typename EI<v1 + 0 * sizeof(T) == 1>::type> {
  struct In { static constexpr long val = 1; };
};
constexpr int sc1z = sizeof(SC1<char>);
template <class T> using YC1 = IC<long, T::val>;
template <class T> struct SD1 {};
template <> struct SD1<IC<long, 0>> { static constexpr long f(); };
template <> struct SD1<IC<long, 1>> { static constexpr long f(); };
constexpr long SD1<IC<long, v1>>::f() { return 1; }
template <class U> using YD1 = IC<bool, HasF<SD1<IC<long, 0 * sizeof(U)>>>>;
using ya1 = YA1<sa1m>;
using yb1 = YB1<SB1<IC<long, 0>>::s>;
using yc1 = YC1<SC1<char>::In>;
using yd1 = YD1<char>;
static_assert(ya1::value == 0 && yb1::value == 0 && yc1::value == 1 && !yd1::value);
namespace n1 { int f1(Tag); }
long x1 = p1(n1::Tag{});

// Charged world, readers after the late charge.
namespace n2 { struct Tag {}; }
template <class T> auto p2(T t) -> decltype(f2(t), 0) { return 0; }
constexpr long p2(...) { return 1; }
constexpr long v2 = p2(n2::Tag{});
template <class T> struct SA2 { static constexpr long f() { return 0; } };
using sa2m = SA2<IC<long, 0>>;
template <> struct SA2<IC<long, v2>> { static constexpr long f() { return 1; } };
template <class T> using YA2 = IC<long, T::f()>;
template <class T> struct SB2 { static const long s; };
template <class T> constexpr long SB2<T>::s = 0;
constexpr int sb2z = sizeof(SB2<IC<long, 0>>);
template <> constexpr long SB2<IC<long, v2>>::s = 1;
template <const long &R> using YB2 = IC<long, R>;
template <class T, class = void> struct SC2 { struct In { static constexpr long val = 0; }; };
template <class T> struct SC2<T, typename EI<v2 + 0 * sizeof(T) == 1>::type> {
  struct In { static constexpr long val = 1; };
};
constexpr int sc2z = sizeof(SC2<char>);
template <class T> using YC2 = IC<long, T::val>;
template <class T> struct SD2 {};
template <> struct SD2<IC<long, 0>> { static constexpr long f(); };
template <> struct SD2<IC<long, 1>> { static constexpr long f(); };
constexpr long SD2<IC<long, v2>>::f() { return 1; }
template <class U> using YD2 = IC<bool, HasF<SD2<IC<long, 0 * sizeof(U)>>>>;
namespace n2 { int f2(Tag); }
long x2 = p2(n2::Tag{});
using ya2 = YA2<sa2m>;
using yb2 = YB2<SB2<IC<long, 0>>::s>;
using yc2 = YC2<SC2<char>::In>;
using yd2 = YD2<char>;
static_assert(ya2::value == 0 && yb2::value == 0 && yc2::value == 1 && !yd2::value);

// Clean world, readers before the second call.
namespace n3 { struct Tag {}; }
template <class T> auto p3(T t) -> decltype(f3(t), 0) { return 0; }
constexpr long p3(...) { return 1; }
constexpr long v3 = p3(n3::Tag{});
template <class T> struct SA3 { static constexpr long f() { return 0; } };
using sa3m = SA3<IC<long, 0>>;
template <> struct SA3<IC<long, v3>> { static constexpr long f() { return 1; } };
template <class T> using YA3 = IC<long, T::f()>;
template <class T> struct SB3 { static const long s; };
template <class T> constexpr long SB3<T>::s = 0;
constexpr int sb3z = sizeof(SB3<IC<long, 0>>);
template <> constexpr long SB3<IC<long, v3>>::s = 1;
template <const long &R> using YB3 = IC<long, R>;
template <class T, class = void> struct SC3 { struct In { static constexpr long val = 0; }; };
template <class T> struct SC3<T, typename EI<v3 + 0 * sizeof(T) == 1>::type> {
  struct In { static constexpr long val = 1; };
};
constexpr int sc3z = sizeof(SC3<char>);
template <class T> using YC3 = IC<long, T::val>;
template <class T> struct SD3 {};
template <> struct SD3<IC<long, 0>> { static constexpr long f(); };
template <> struct SD3<IC<long, 1>> { static constexpr long f(); };
constexpr long SD3<IC<long, v3>>::f() { return 1; }
template <class U> using YD3 = IC<bool, HasF<SD3<IC<long, 0 * sizeof(U)>>>>;
using ya3 = YA3<sa3m>;
using yb3 = YB3<SB3<IC<long, 0>>::s>;
using yc3 = YC3<SC3<char>::In>;
using yd3 = YD3<char>;
static_assert(ya3::value == 0 && yb3::value == 0 && yc3::value == 1 && !yd3::value);
long x3 = p3(n3::Tag{});

// Clean world, readers after the second call.
namespace n4 { struct Tag {}; }
template <class T> auto p4(T t) -> decltype(f4(t), 0) { return 0; }
constexpr long p4(...) { return 1; }
constexpr long v4 = p4(n4::Tag{});
template <class T> struct SA4 { static constexpr long f() { return 0; } };
using sa4m = SA4<IC<long, 0>>;
template <> struct SA4<IC<long, v4>> { static constexpr long f() { return 1; } };
template <class T> using YA4 = IC<long, T::f()>;
template <class T> struct SB4 { static const long s; };
template <class T> constexpr long SB4<T>::s = 0;
constexpr int sb4z = sizeof(SB4<IC<long, 0>>);
template <> constexpr long SB4<IC<long, v4>>::s = 1;
template <const long &R> using YB4 = IC<long, R>;
template <class T, class = void> struct SC4 { struct In { static constexpr long val = 0; }; };
template <class T> struct SC4<T, typename EI<v4 + 0 * sizeof(T) == 1>::type> {
  struct In { static constexpr long val = 1; };
};
constexpr int sc4z = sizeof(SC4<char>);
template <class T> using YC4 = IC<long, T::val>;
template <class T> struct SD4 {};
template <> struct SD4<IC<long, 0>> { static constexpr long f(); };
template <> struct SD4<IC<long, 1>> { static constexpr long f(); };
constexpr long SD4<IC<long, v4>>::f() { return 1; }
template <class U> using YD4 = IC<bool, HasF<SD4<IC<long, 0 * sizeof(U)>>>>;
long x4 = p4(n4::Tag{});
using ya4 = YA4<sa4m>;
using yb4 = YB4<SB4<IC<long, 0>>::s>;
using yc4 = YC4<SC4<char>::In>;
using yd4 = YD4<char>;
static_assert(ya4::value == 0 && yb4::value == 0 && yc4::value == 1 && !yd4::value);
