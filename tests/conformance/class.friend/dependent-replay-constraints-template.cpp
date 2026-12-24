// [temp.constr.atomic]: a function template's constraints are substituted without
// a new access check of the constructors and destructors in them, as in clang 22.
// clang 19 checks them and finds these unsatisfied in R<long>.
//@ expect: compile-ok
//@ requires: clang>=22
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
template <class Z> struct R {
  template <class T> requires (sizeof(C(1)) > 0) int lead(T);
  char lead(...);
  template <class T> int trail(T) requires (sizeof((D(), 1)) > 0);
  char trail(...);
  template <class T> requires (sizeof(T) > 0 && sizeof(new C(1)) > 0) int both(T);
  char both(...);
  template <class T> requires (sizeof((delete dv<D *>(), 1)) > 0) int del(T);
  char del(...);
  template <Big<sizeof(C(1))> T> int conc(T);
  char conc(...);
};
static_assert(sizeof(dv<R<int>>().lead(1)) == sizeof(int));
static_assert(sizeof(dv<R<long>>().lead(1)) == sizeof(int));
static_assert(sizeof(dv<R<long>>().trail(1)) == sizeof(int));
static_assert(sizeof(dv<R<long>>().both(1)) == sizeof(int));
static_assert(sizeof(dv<R<long>>().del(1)) == sizeof(int));
static_assert(sizeof(dv<R<long>>().conc(1)) == sizeof(int));
