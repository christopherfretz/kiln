// Positive controls (WP-5018): sizeof and alignof of fixed-layout types
// (named, or as the type of an expression operand)
// and the pure type traits keep every key kind complete.
// [expr.sizeof], [expr.alignof], [meta.unary.cat], [meta.rel].
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: unproven-operand-controls.refs

template <class T, T v> struct IC { static constexpr T value = v; };
template <class T> struct Id { using type = T; };
struct Plain { int a; char b; };
template <class T> struct Box {};
template <class T> struct Mk { static T make(); };
template <class T, bool B = sizeof(typename Id<T>::type) == sizeof(int)> struct D1 : IC<bool, B> {};
template <class T, bool B = alignof(typename Id<T>::type) == alignof(Plain)> struct D2 : IC<bool, B> {};
template <class T, bool B = __is_same(typename Id<T>::type, int)> struct D3 : IC<bool, B> {};
template <class T, bool B = __is_class(Box<T>) && !__is_integral(Box<T>)> struct D4 : IC<bool, B> {};
// An expression operand: only the layout of its type is read.
template <class T, bool B = sizeof(Mk<T>::make()) == sizeof(int)> struct D5 : IC<bool, B> {};
template <class T> using A1 = IC<unsigned, sizeof(typename Id<T>::type)>;
template <class T> using A2 = IC<bool, __is_same(Box<T>, Box<int>)>;
template <class T, IC<unsigned, sizeof(typename Id<T>::type)> V = {}> struct N1 {
  static constexpr unsigned value = V.value;
};
template <class T> concept C1 = sizeof(typename Id<T>::type) == 4;
template <class T> concept C2 = __is_same(typename Id<T>::type, int);
static_assert(D1<int>::value && !D1<char>::value);
static_assert(D2<int>::value && !D2<char>::value);
static_assert(D3<int>::value && !D3<char>::value);
static_assert(D4<int>::value && D4<char>::value);
static_assert(D5<int>::value && !D5<char>::value);
static_assert(A1<int>::value == 4 && A1<char>::value == 1);
static_assert(A2<int>::value && !A2<char>::value);
static_assert(N1<int>::value == 4 && N1<char>::value == 1);
static_assert(C1<int> && !C1<char>);
static_assert(C2<int> && !C2<char>);
