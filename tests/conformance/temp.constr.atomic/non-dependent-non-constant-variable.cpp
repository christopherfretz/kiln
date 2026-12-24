// [temp.concept]/6, [temp.pre]/9, [temp.inst]/8: a constraint is an unevaluated
// operand, so a variable it names is not odr-used, and one that is not
// usable in constant expressions is not needed for constant evaluation
// either: its definition is not instantiated when the satisfaction is decided.
// g++ 13, 14 and 16.1 accept these; clang instantiates the variables (WP-5599).
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 19 and 22 instantiate the variables
template <class T> int v = T::none;
template <class T> thread_local int tls = T::none;
template <class T> struct M {
  static int s;
  static inline int i = T::none;
};
template <class T> int M<T>::s = T::none;
struct B { static constexpr bool value = true; };
template <class T> constexpr bool ok = T::value;

template <class T> concept C1 = bool(true || v<int> == 1);
static_assert(C1<int>);
template <class T> concept C2 = bool(true || M<int>::s == 1);
static_assert(C2<int>);
template <class T> concept C3 = bool(true || M<int>::i == 1);
static_assert(C3<int>);
template <class T> concept C4 = !(false && v<int> == 1);
static_assert(C4<int>);
template <class T> concept C5 = (true ? true : bool(v<int>));
static_assert(C5<int>);
template <class T> concept C6 = &v<int> != nullptr;
static_assert(C6<int>);
template <class T> concept C7 = bool(true || tls<int> == 1);
static_assert(C7<int>);

template <class T> requires (bool(true || v<int> == 1)) int f1(T);
int x1 = sizeof(f1(1));
template <class T> int f2(T) requires (bool(true || M<int>::s == 1));
int x2 = sizeof(f2(1));
template <class T> requires (bool(true || v<int> == 1)) struct S1 {};
S1<int> s1;
C1 auto a1 = 1;
template <class T> int g1() { static_assert(C1<int> && C2<T>); return 0; }
int x3 = g1<char>();

// A variable usable in constant expressions still is needed.
template <class T> concept C8 = bool(true || ok<B>);
static_assert(C8<int>);
