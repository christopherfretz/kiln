// [class.friend], [temp.constr.atomic]: a constructor or destructor in a part of
// a member the class does not form with itself (a constraint, a parameter, a type
// default, a scoped enumerator) is no error of the class that is not the friend.
//@ expect: compile-ok
//@ std: c++20

template <class T> T dv();
template <class T, int N> concept Big = N > 0;
template <class Z> struct R;
class C {
  C(int) {}
  friend struct R<int>;

public:
  C();
};
class D {
  ~D();
  friend struct R<int>;

public:
  D();
};

// A constraint of a member template does not make R<long> an error: the
// substitution of a function template's constraints checks no access again.
template <class Z> struct R {
  int lead(int);
  template <class T> requires (sizeof(C(1)) > 0) int lead(T);
  char lead(...);
  int trail(int);
  template <class T> int trail(T) requires (sizeof((D(), 1)) > 0);
  char trail(...);
  int both(int);
  template <class T> requires (sizeof(T) > 0 && sizeof(new C(1)) > 0) int both(T);
  char both(...);
  int del(int);
  template <class T> requires (sizeof((delete dv<D *>(), 1)) > 0) int del(T);
  char del(...);

  // The other parts of a member function template.
  int param(int, int);
  template <class T> int param(T, decltype(C(1), 1));
  char param(...);
  int deflt(int);
  template <class T, class V = decltype(C(1))> int deflt(T);
  char deflt(...);

  // A function that is no template: the constraint is not satisfied where
  // the constructor is private.
  static int plain(int) requires (sizeof(C(1)) > 0);
  static char plain(...);
  static int plain_dtor(int) requires (sizeof((D(), 1)) > 0);
  static char plain_dtor(...);
};
static_assert(sizeof(dv<R<int>>().lead(1L)) == sizeof(int));
static_assert(sizeof(dv<R<long>>().lead(1L)) == sizeof(int));
static_assert(sizeof(dv<R<long>>().trail(1L)) == sizeof(int));
static_assert(sizeof(dv<R<long>>().both(1L)) == sizeof(int));
static_assert(sizeof(dv<R<long>>().del(1L)) == sizeof(int));
static_assert(sizeof(dv<R<long>>().param(1L, 1)) == sizeof(int));
static_assert(sizeof(dv<R<long>>().deflt(1L)) == sizeof(int));
static_assert(sizeof(R<int>::plain(1)) == sizeof(int));
static_assert(sizeof(R<long>::plain(1)) == sizeof(char));
static_assert(sizeof(R<int>::plain_dtor(1)) == sizeof(int));
static_assert(sizeof(R<long>::plain_dtor(1)) == sizeof(char));

// Members nobody uses: the class is complete without them.
template <class Z> struct S;
class E {
  E(int) {}
  friend struct S<int>;

public:
  E();
};
template <class Z> struct S {
  template <class T> requires (sizeof(E(1)) > 0) struct N {};
  template <class T> requires (sizeof(E(1)) > 0) using A = int;
  template <class T> requires (sizeof(E(1)) > 0) S(T);
  template <Big<sizeof(E(1))> T> struct K {};
  template <class T, class V = decltype(E(1))> struct M {};
  template <class T, decltype(E(1), 1) N> int nttp(T);
  void fn() requires (sizeof(E(1)) > 0);
  void arg(decltype(E(1), 1));
  enum class En { e = sizeof(E(1)) };
  int init = sizeof(E((int)sizeof(Z)));
  S();
};
static_assert(sizeof(S<int>) == sizeof(int) && sizeof(S<long>) == sizeof(int));
S<int>::N<int> n;
S<int>::A<int> a;

// The function befriended, not the class: a member of a local class.
template <class T> int f(T);
class F {
  F(int) {}
  friend int f<int>(int);
};
template <class T> int f(T) {
  struct L {
    static int g(int) requires (sizeof(F(1)) > 0);
    static char g(...);
  };
  return sizeof(L::g(1));
}
template int f<int>(int);
template int f<long>(long);
