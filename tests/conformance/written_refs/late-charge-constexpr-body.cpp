// Late charges reach the readers of a constexpr function's body bit
// (WP-5131, spec/ast.md §18.14.11). A constexpr body whose call makes a
// failed deduction conserves the `Deduction` key into its body bit while
// the key is certified (rule K), and ends clear with the bit pending on it.
// A later call with the same arguments, after a declaration that ADL now
// finds, marks the key `diverged`: a late charge. Every reader of the body
// bit reads a pending one, so every key that evaluates the body is charged
// at the end of the unit: an alias calling it (`A`), an alias reading a
// variable initialized by a call (`B`), a body calling it (`C`), a lambda
// called in a constexpr body (`L`), a static member function (`M`), a
// member function (`K`), a satisfaction cached at namespace scope that an
// alias finds in the cache (`D`), a constexpr function template whose body
// calls it (`F`), and a second reader of each (`<int>`). The verdict is the
// same whether the readers come before the late charge (`*1`) or after it
// (`*2`). In the clean world nothing is declared between the two calls,
// the key never diverges, and the same readers stay certified (`*3`, `*4`).
// The eager twin (`*5`): a call that passes, then an overload that makes it
// ambiguous, so the body's own failed run commits a key that the pass
// already marked diverged; the body bit is set at once. A body defined
// after the divergence (`*6`) makes a deduction that succeeds there, so it
// relies on no failed key and its readers stay certified, as the readers of
// a variable initialized there do.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: late-charge-constexpr-body.refs

template <class T, T V> struct IC { static constexpr T value = V; };

// Charged world, readers before the late charge.
namespace n1 { struct Tag {}; }
template <class T> constexpr auto p1(T t) -> decltype(f1(t), 0L) { return 0; }
constexpr long p1(...) { return 1; }
constexpr long fb1() { return p1(n1::Tag{}); }
constexpr long fc1() { return fb1() + 1; }
constexpr long vb1 = fb1();
constexpr long fl1() { return [] { return p1(n1::Tag{}); }(); }
struct S1 { static constexpr long m() { return p1(n1::Tag{}); } constexpr long k() const { return p1(n1::Tag{}); } };
template <class T> concept Q1 = fb1() + 0 * sizeof(T) == 1;
template <class T> constexpr long ft1(T) { return fb1(); }
template <class T> using A1 = IC<long, fb1() + 0 * sizeof(T)>;
template <class T> using B1 = IC<long, vb1 + 0 * sizeof(T)>;
template <class T> using C1 = IC<long, fc1() + 0 * sizeof(T)>;
template <class T> using L1 = IC<long, fl1() + 0 * sizeof(T)>;
template <class T> using M1 = IC<long, S1::m() + 0 * sizeof(T)>;
template <class T> using K1 = IC<long, S1{}.k() + 0 * sizeof(T)>;
template <class T> using D1 = IC<bool, Q1<T>>;
template <class T> using F1 = IC<long, ft1(T{})>;
using a1 = A1<char>;
using b1 = B1<char>;
using c1 = C1<char>;
using l1 = L1<char>;
using m1 = M1<char>;
using k1 = K1<char>;
static_assert(Q1<char>);
using d1 = D1<char>;
using f1x = F1<char>;
using a1i = A1<int>;
using d1i = D1<int>;
using f1i = F1<int>;
namespace n1 { int f1(Tag); }
long x1 = p1(n1::Tag{});

// Charged world, readers after the late charge.
namespace n2 { struct Tag {}; }
template <class T> constexpr auto p2(T t) -> decltype(f2(t), 0L) { return 0; }
constexpr long p2(...) { return 1; }
constexpr long fb2() { return p2(n2::Tag{}); }
constexpr long fc2() { return fb2() + 1; }
constexpr long vb2 = fb2();
constexpr long fl2() { return [] { return p2(n2::Tag{}); }(); }
struct S2 { static constexpr long m() { return p2(n2::Tag{}); } constexpr long k() const { return p2(n2::Tag{}); } };
template <class T> concept Q2 = fb2() + 0 * sizeof(T) == 1;
template <class T> constexpr long ft2(T) { return fb2(); }
namespace n2 { int f2(Tag); }
long x2 = p2(n2::Tag{});
template <class T> using A2 = IC<long, fb2() + 0 * sizeof(T)>;
template <class T> using B2 = IC<long, vb2 + 0 * sizeof(T)>;
template <class T> using C2 = IC<long, fc2() + 0 * sizeof(T)>;
template <class T> using L2 = IC<long, fl2() + 0 * sizeof(T)>;
template <class T> using M2 = IC<long, S2::m() + 0 * sizeof(T)>;
template <class T> using K2 = IC<long, S2{}.k() + 0 * sizeof(T)>;
template <class T> using D2 = IC<bool, Q2<T>>;
template <class T> using F2 = IC<long, ft2(T{})>;
using a2 = A2<char>;
using b2 = B2<char>;
using c2 = C2<char>;
using l2 = L2<char>;
using m2 = M2<char>;
using k2 = K2<char>;
static_assert(Q2<char>);
using d2 = D2<char>;
using f2x = F2<char>;
using a2i = A2<int>;
using d2i = D2<int>;
using f2i = F2<int>;

// Clean world, readers before the second call.
namespace n3 { struct Tag {}; }
template <class T> constexpr auto p3(T t) -> decltype(f3(t), 0L) { return 0; }
constexpr long p3(...) { return 1; }
constexpr long fb3() { return p3(n3::Tag{}); }
constexpr long fc3() { return fb3() + 1; }
constexpr long vb3 = fb3();
constexpr long fl3() { return [] { return p3(n3::Tag{}); }(); }
struct S3 { static constexpr long m() { return p3(n3::Tag{}); } constexpr long k() const { return p3(n3::Tag{}); } };
template <class T> concept Q3 = fb3() + 0 * sizeof(T) == 1;
template <class T> constexpr long ft3(T) { return fb3(); }
template <class T> using A3 = IC<long, fb3() + 0 * sizeof(T)>;
template <class T> using B3 = IC<long, vb3 + 0 * sizeof(T)>;
template <class T> using C3 = IC<long, fc3() + 0 * sizeof(T)>;
template <class T> using L3 = IC<long, fl3() + 0 * sizeof(T)>;
template <class T> using M3 = IC<long, S3::m() + 0 * sizeof(T)>;
template <class T> using K3 = IC<long, S3{}.k() + 0 * sizeof(T)>;
template <class T> using D3 = IC<bool, Q3<T>>;
template <class T> using F3 = IC<long, ft3(T{})>;
using a3 = A3<char>;
using b3 = B3<char>;
using c3 = C3<char>;
using l3 = L3<char>;
using m3 = M3<char>;
using k3 = K3<char>;
static_assert(Q3<char>);
using d3 = D3<char>;
using f3x = F3<char>;
using a3i = A3<int>;
using d3i = D3<int>;
using f3i = F3<int>;
long x3 = p3(n3::Tag{});

// Clean world, readers after the second call.
namespace n4 { struct Tag {}; }
template <class T> constexpr auto p4(T t) -> decltype(f4(t), 0L) { return 0; }
constexpr long p4(...) { return 1; }
constexpr long fb4() { return p4(n4::Tag{}); }
constexpr long fc4() { return fb4() + 1; }
constexpr long vb4 = fb4();
constexpr long fl4() { return [] { return p4(n4::Tag{}); }(); }
struct S4 { static constexpr long m() { return p4(n4::Tag{}); } constexpr long k() const { return p4(n4::Tag{}); } };
template <class T> concept Q4 = fb4() + 0 * sizeof(T) == 1;
template <class T> constexpr long ft4(T) { return fb4(); }
long x4 = p4(n4::Tag{});
template <class T> using A4 = IC<long, fb4() + 0 * sizeof(T)>;
template <class T> using B4 = IC<long, vb4 + 0 * sizeof(T)>;
template <class T> using C4 = IC<long, fc4() + 0 * sizeof(T)>;
template <class T> using L4 = IC<long, fl4() + 0 * sizeof(T)>;
template <class T> using M4 = IC<long, S4::m() + 0 * sizeof(T)>;
template <class T> using K4 = IC<long, S4{}.k() + 0 * sizeof(T)>;
template <class T> using D4 = IC<bool, Q4<T>>;
template <class T> using F4 = IC<long, ft4(T{})>;
using a4 = A4<char>;
using b4 = B4<char>;
using c4 = C4<char>;
using l4 = L4<char>;
using m4 = M4<char>;
using k4 = K4<char>;
static_assert(Q4<char>);
using d4 = D4<char>;
using f4x = F4<char>;
using a4i = A4<int>;
using d4i = D4<int>;
using f4i = F4<int>;

// Eager twin: the key is diverged when the body's failed run commits it.
namespace n5 { struct Tag {}; int f5(Tag, long); }
template <class T, class = decltype(f5(T{}, 0))> constexpr long p5(int) { return 0; }
template <class T> constexpr long p5(...) { return 1; }
long x5 = p5<n5::Tag>(0);
namespace n5 { int f5(Tag, unsigned); }
constexpr long fb5() { return p5<n5::Tag>(0); }
constexpr long fc5() { return fb5() + 1; }
constexpr long vb5 = fb5();
template <class T> using A5 = IC<long, fb5() + 0 * sizeof(T)>;
template <class T> using B5 = IC<long, vb5 + 0 * sizeof(T)>;
template <class T> using C5 = IC<long, fc5() + 0 * sizeof(T)>;
using a5 = A5<char>;
using b5 = B5<char>;
using c5 = C5<char>;

// A body defined after the divergence: its deduction succeeds.
namespace n6 { struct Tag {}; }
template <class T> constexpr auto p6(T t) -> decltype(f6(t), 0L) { return 0; }
constexpr long p6(...) { return 1; }
constexpr long v6 = p6(n6::Tag{});
namespace n6 { int f6(Tag); }
long x6 = p6(n6::Tag{});
constexpr long fb6() { return p6(n6::Tag{}); }
constexpr long vb6 = fb6();
constexpr long w6 = p6(n6::Tag{});
template <class T> using A6 = IC<long, fb6() + 0 * sizeof(T)>;
template <class T> using B6 = IC<long, vb6 + 0 * sizeof(T)>;
template <class T> using W6 = IC<long, w6 + 0 * sizeof(T)>;
using a6 = A6<char>;
using b6 = B6<char>;
using w6x = W6<char>;

static_assert(a1::value == 1 && a2::value == 1 && a3::value == 1 && a4::value == 1);
static_assert(a5::value == 1 && a6::value == 0 && w6x::value == 0);
