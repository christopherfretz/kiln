// Late charges reach the readers of a bit (WP-5121, spec/ast.md
// §18.14.11). A namespace-scope variable whose initializer makes a failed
// deduction conserves the `Deduction` key into its extent bit while the key
// is certified (rule K). A later call with the same arguments, after a
// declaration that ADL now finds, passes the step the first attempt failed
// at, which marks the key `diverged`: a late charge. The variable's bit
// was published clear but pending on that key, so every key that read the
// variable (an alias template's substitution `A`; a variable whose own
// initializer read it, through an alias reading that one, `B`; a
// satisfaction cached at namespace scope, through an alias that finds it in
// the cache, `D`) is charged at the end of the unit, whether it read the
// bit before the late
// charge (`*1`) or after it (`*2`): the order twins agree. In the clean
// world nothing is declared between the two calls, the key never
// diverges, and the same readers stay certified in both orders (`*3`,
// `*4`): a wait that receives no charge costs nothing.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: late-charge-twins.refs

template <class T, T V> struct IC { static constexpr T value = V; };

// Charged world, readers before the late charge.
namespace n1 { struct Tag {}; }
template <class T> auto p1(T t) -> decltype(f1(t), 0) { return 0; }
constexpr long p1(...) { return 1; }
constexpr long v1 = p1(n1::Tag{});
constexpr long w1 = v1 + 1;
template <class T> using A1 = IC<long, v1 + 0 * sizeof(T)>;
template <class T> using B1 = IC<long, w1 + 0 * sizeof(T)>;
template <class T> concept C1 = v1 + 0 * sizeof(T) == 1;
using a1 = A1<char>;
using b1 = B1<char>;
static_assert(C1<char>);
template <class T> using D1 = IC<bool, C1<T>>;
using d1 = D1<char>;
namespace n1 { int f1(Tag); }
long x1 = p1(n1::Tag{});

// Charged world, readers after the late charge.
namespace n2 { struct Tag {}; }
template <class T> auto p2(T t) -> decltype(f2(t), 0) { return 0; }
constexpr long p2(...) { return 1; }
constexpr long v2 = p2(n2::Tag{});
constexpr long w2 = v2 + 1;
template <class T> using A2 = IC<long, v2 + 0 * sizeof(T)>;
template <class T> using B2 = IC<long, w2 + 0 * sizeof(T)>;
template <class T> concept C2 = v2 + 0 * sizeof(T) == 1;
namespace n2 { int f2(Tag); }
long x2 = p2(n2::Tag{});
using a2 = A2<char>;
using b2 = B2<char>;
static_assert(C2<char>);
template <class T> using D2 = IC<bool, C2<T>>;
using d2 = D2<char>;

// Clean world, readers before the second call.
namespace n3 { struct Tag {}; }
template <class T> auto p3(T t) -> decltype(f3(t), 0) { return 0; }
constexpr long p3(...) { return 1; }
constexpr long v3 = p3(n3::Tag{});
constexpr long w3 = v3 + 1;
template <class T> using A3 = IC<long, v3 + 0 * sizeof(T)>;
template <class T> using B3 = IC<long, w3 + 0 * sizeof(T)>;
template <class T> concept C3 = v3 + 0 * sizeof(T) == 1;
using a3 = A3<char>;
using b3 = B3<char>;
static_assert(C3<char>);
template <class T> using D3 = IC<bool, C3<T>>;
using d3 = D3<char>;
long x3 = p3(n3::Tag{});

// Clean world, readers after the second call.
namespace n4 { struct Tag {}; }
template <class T> auto p4(T t) -> decltype(f4(t), 0) { return 0; }
constexpr long p4(...) { return 1; }
constexpr long v4 = p4(n4::Tag{});
constexpr long w4 = v4 + 1;
template <class T> using A4 = IC<long, v4 + 0 * sizeof(T)>;
template <class T> using B4 = IC<long, w4 + 0 * sizeof(T)>;
template <class T> concept C4 = v4 + 0 * sizeof(T) == 1;
long x4 = p4(n4::Tag{});
using a4 = A4<char>;
using b4 = B4<char>;
static_assert(C4<char>);
template <class T> using D4 = IC<bool, C4<T>>;
using d4 = D4<char>;
