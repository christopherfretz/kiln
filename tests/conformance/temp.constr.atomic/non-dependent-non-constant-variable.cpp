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
// Neither reference nor constexpr nor const integral ([expr.const]).
template <class T> constinit int ci = T::none;
template <class T> const volatile int cv = T::none;
template <class T> const double cd = T::none;
template <class T> int *const cp = T::none;
struct L { int x; };
template <class T> const L cl = T::none;
template <class T> struct Q {
  static constinit int i;
  static const double d;
  static inline const volatile int v = T::none;
};
template <class T> constinit int Q<T>::i = T::none;
template <class T> const double Q<T>::d = T::none;
template <class T> concept D1 = bool(true || ci<int> == 1);
template <class T> concept D2 = bool(true || cv<int> == 1);
template <class T> concept D3 = bool(true || cd<int> == 1);
template <class T> concept D4 = bool(true || cp<int> == nullptr);
template <class T> concept D5 = bool(true || cl<int>.x == 1);
template <class T> concept D6 = bool(true || Q<int>::i == 1);
template <class T> concept D7 = bool(true || Q<int>::d == 1);
template <class T> concept D8 = bool(true || Q<int>::v == 1);
static_assert(D1<int> && D2<int> && D3<int> && D4<int> && D5<int> && D6<int> && D7<int> && D8<int>);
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
int object;
template <class T> int &ref = object;
template <class T> struct R { static const int &cref; static const int k; };
template <class T> const int &R<T>::cref = object;
template <class T> const int R<T>::k = 7;
template <class T> concept C9 = &ref<int> == &object && &R<int>::cref == &object && R<int>::k == 7;
static_assert(C9<int>);
