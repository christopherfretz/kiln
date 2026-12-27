// The bit of a variable of dependent type waits on late charges (WP-5824,
// spec/ast.md §18.14.11). Its initializer's walk relies on body bits that are
// clear but pending and on keys that are certified now; either can still be
// charged when a later repeat of a deduction disagrees with its first run
// (WP-5121). The walk decides nothing early: the bit is pending on what it
// relied on, and its readers with it. Four worlds, as in
// late-charge-constexpr-body: the reader before the late overload (1) and
// after it (2), both charged; the same with no overload declared (3, 4),
// both complete.
//   `A`: a body that makes the deduction; `B`: one call further; `D`: a body
//   that evaluates a concept; `G`: a body that names a static data member
//   whose initializer is a concept-id; `V`:
//   the initializer names a variable of dependent type that waits.
// Each has its twin of type `long` (`I...`), with the same verdict but for
// `IG1` and `IG2`, a known gap (WP-5864): the reader reads `cert=1` though the
// satisfaction and the deduction its value uses are not certified.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-var-init-late.refs

template <class T, T V> struct IC { static constexpr T value = V; };

// Charged, readers before the late overload.
namespace n1 { struct Tag {}; }
template <class T> constexpr auto p1(T t) -> decltype(f1(t), 0L) { return 0; }
constexpr long p1(...) { return 1; }
template <class U> concept C1 = p1(U{}) == 1;
template <class U> struct S1 { static constexpr bool k = C1<U>; };
constexpr long qa1() { return p1(n1::Tag{}); }
constexpr long qb1() { return qa1() + 1; }
constexpr long qd1() { return C1<n1::Tag>; }
constexpr long qg1() { return S1<n1::Tag>::k; }
template <class T> constexpr T va1 = qa1();
template <class T> using A1 = IC<long, va1<T>>;
template <class T> constexpr long via1 = qa1();
template <class T> using IA1 = IC<long, via1<T>>;
template <class T> constexpr T vb1 = qb1();
template <class T> using B1 = IC<long, vb1<T>>;
template <class T> constexpr long vib1 = qb1();
template <class T> using IB1 = IC<long, vib1<T>>;
template <class T> constexpr T vd1 = qd1();
template <class T> using D1 = IC<long, vd1<T>>;
template <class T> constexpr long vid1 = qd1();
template <class T> using ID1 = IC<long, vid1<T>>;
template <class T> constexpr T vg1 = qg1();
template <class T> using G1 = IC<long, vg1<T>>;
template <class T> constexpr long vig1 = qg1();
template <class T> using IG1 = IC<long, vig1<T>>;
template <class T> constexpr T vv1 = va1<long>;
template <class T> using V1 = IC<long, vv1<T>>;
template <class T> constexpr long viv1 = va1<long>;
template <class T> using IV1 = IC<long, viv1<T>>;
using ra1 = A1<long>;
using ria1 = IA1<long>;
using rb1 = B1<long>;
using rib1 = IB1<long>;
using rd1 = D1<long>;
using rid1 = ID1<long>;
using rg1 = G1<long>;
using rig1 = IG1<long>;
using rv1 = V1<long>;
using riv1 = IV1<long>;
namespace n1 { int f1(Tag); }
long x1 = p1(n1::Tag{});

// Charged, readers after it.
namespace n2 { struct Tag {}; }
template <class T> constexpr auto p2(T t) -> decltype(f2(t), 0L) { return 0; }
constexpr long p2(...) { return 1; }
template <class U> concept C2 = p2(U{}) == 1;
template <class U> struct S2 { static constexpr bool k = C2<U>; };
constexpr long qa2() { return p2(n2::Tag{}); }
constexpr long qb2() { return qa2() + 1; }
constexpr long qd2() { return C2<n2::Tag>; }
constexpr long qg2() { return S2<n2::Tag>::k; }
template <class T> constexpr T va2 = qa2();
template <class T> using A2 = IC<long, va2<T>>;
template <class T> constexpr long via2 = qa2();
template <class T> using IA2 = IC<long, via2<T>>;
template <class T> constexpr T vb2 = qb2();
template <class T> using B2 = IC<long, vb2<T>>;
template <class T> constexpr long vib2 = qb2();
template <class T> using IB2 = IC<long, vib2<T>>;
template <class T> constexpr T vd2 = qd2();
template <class T> using D2 = IC<long, vd2<T>>;
template <class T> constexpr long vid2 = qd2();
template <class T> using ID2 = IC<long, vid2<T>>;
template <class T> constexpr T vg2 = qg2();
template <class T> using G2 = IC<long, vg2<T>>;
template <class T> constexpr long vig2 = qg2();
template <class T> using IG2 = IC<long, vig2<T>>;
template <class T> constexpr T vv2 = va2<long>;
template <class T> using V2 = IC<long, vv2<T>>;
template <class T> constexpr long viv2 = va2<long>;
template <class T> using IV2 = IC<long, viv2<T>>;
namespace n2 { int f2(Tag); }
long x2 = p2(n2::Tag{});
using ra2 = A2<long>;
using ria2 = IA2<long>;
using rb2 = B2<long>;
using rib2 = IB2<long>;
using rd2 = D2<long>;
using rid2 = ID2<long>;
using rg2 = G2<long>;
using rig2 = IG2<long>;
using rv2 = V2<long>;
using riv2 = IV2<long>;

// Clean, readers before the second call.
namespace n3 { struct Tag {}; }
template <class T> constexpr auto p3(T t) -> decltype(f3(t), 0L) { return 0; }
constexpr long p3(...) { return 1; }
template <class U> concept C3 = p3(U{}) == 1;
template <class U> struct S3 { static constexpr bool k = C3<U>; };
constexpr long qa3() { return p3(n3::Tag{}); }
constexpr long qb3() { return qa3() + 1; }
constexpr long qd3() { return C3<n3::Tag>; }
constexpr long qg3() { return S3<n3::Tag>::k; }
template <class T> constexpr T va3 = qa3();
template <class T> using A3 = IC<long, va3<T>>;
template <class T> constexpr long via3 = qa3();
template <class T> using IA3 = IC<long, via3<T>>;
template <class T> constexpr T vb3 = qb3();
template <class T> using B3 = IC<long, vb3<T>>;
template <class T> constexpr long vib3 = qb3();
template <class T> using IB3 = IC<long, vib3<T>>;
template <class T> constexpr T vd3 = qd3();
template <class T> using D3 = IC<long, vd3<T>>;
template <class T> constexpr long vid3 = qd3();
template <class T> using ID3 = IC<long, vid3<T>>;
template <class T> constexpr T vg3 = qg3();
template <class T> using G3 = IC<long, vg3<T>>;
template <class T> constexpr long vig3 = qg3();
template <class T> using IG3 = IC<long, vig3<T>>;
template <class T> constexpr T vv3 = va3<long>;
template <class T> using V3 = IC<long, vv3<T>>;
template <class T> constexpr long viv3 = va3<long>;
template <class T> using IV3 = IC<long, viv3<T>>;
using ra3 = A3<long>;
using ria3 = IA3<long>;
using rb3 = B3<long>;
using rib3 = IB3<long>;
using rd3 = D3<long>;
using rid3 = ID3<long>;
using rg3 = G3<long>;
using rig3 = IG3<long>;
using rv3 = V3<long>;
using riv3 = IV3<long>;
long x3 = p3(n3::Tag{});

// Clean, readers after it.
namespace n4 { struct Tag {}; }
template <class T> constexpr auto p4(T t) -> decltype(f4(t), 0L) { return 0; }
constexpr long p4(...) { return 1; }
template <class U> concept C4 = p4(U{}) == 1;
template <class U> struct S4 { static constexpr bool k = C4<U>; };
constexpr long qa4() { return p4(n4::Tag{}); }
constexpr long qb4() { return qa4() + 1; }
constexpr long qd4() { return C4<n4::Tag>; }
constexpr long qg4() { return S4<n4::Tag>::k; }
template <class T> constexpr T va4 = qa4();
template <class T> using A4 = IC<long, va4<T>>;
template <class T> constexpr long via4 = qa4();
template <class T> using IA4 = IC<long, via4<T>>;
template <class T> constexpr T vb4 = qb4();
template <class T> using B4 = IC<long, vb4<T>>;
template <class T> constexpr long vib4 = qb4();
template <class T> using IB4 = IC<long, vib4<T>>;
template <class T> constexpr T vd4 = qd4();
template <class T> using D4 = IC<long, vd4<T>>;
template <class T> constexpr long vid4 = qd4();
template <class T> using ID4 = IC<long, vid4<T>>;
template <class T> constexpr T vg4 = qg4();
template <class T> using G4 = IC<long, vg4<T>>;
template <class T> constexpr long vig4 = qg4();
template <class T> using IG4 = IC<long, vig4<T>>;
template <class T> constexpr T vv4 = va4<long>;
template <class T> using V4 = IC<long, vv4<T>>;
template <class T> constexpr long viv4 = va4<long>;
template <class T> using IV4 = IC<long, viv4<T>>;
long x4 = p4(n4::Tag{});
using ra4 = A4<long>;
using ria4 = IA4<long>;
using rb4 = B4<long>;
using rib4 = IB4<long>;
using rd4 = D4<long>;
using rid4 = ID4<long>;
using rg4 = G4<long>;
using rig4 = IG4<long>;
using rv4 = V4<long>;
using riv4 = IV4<long>;

static_assert(ra1::value == 1 && rb1::value == 2 && rd1::value == 1 && rv1::value == 1);
static_assert(ra3::value == 1 && rb3::value == 2 && rd3::value == 1 && rv3::value == 1);
static_assert(ra4::value == 1 && rb4::value == 2 && rd4::value == 1 && rv4::value == 1);
