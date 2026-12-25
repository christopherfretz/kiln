// [expr.prim.req], [temp.constr.atomic]: a requires-expression with a private
// constructor keeps the answer of the pattern, true, in an argument of a
// type-constraint and in the requires-clause of a class's partial specialization,
// as in clang (g++ checks again).
//@ expect: compile-ok
//@ std: c++20

template <class T> T dv();
template <class T, int N> concept Big = N > 0;
template <class Z> struct R;
template <class T> int f(T);
class C {
  constexpr C(int) {}
  friend struct R<int>;
  friend int f<int>(int);
};
template <class Z> struct R {
  static inline Big<(requires { C(1); } ? 4 : 0)> auto var = 1;
  auto ret() -> Big<(requires { C(1); } ? 4 : 0)> auto { return 1; }

  template <class T> struct N { char c; };
  template <class T> requires ((requires { C(1); } ? 4 : 0) > 0) struct N<T *> { int i; };
  template <class T>
    requires requires(T t) { { t } -> Big<(requires { C(1); } ? 4 : 0)>; }
  int comp(T);
  char comp(...);

  // Checked: a variable's partial specialization, a member that is no template.
  template <class T> static constexpr int v = 1;
  template <class T> requires ((requires { C(1); } ? 4 : 0) > 0) static constexpr int v<T *> = 2;
  static int plain(int) requires requires { C(1); };
  static char plain(...);
};
template <class T> int f(T) {
  Big<(requires { C(1); } ? 4 : 0)> auto x = 1;
  return x;
}
int u1 = R<int>::var + R<long>::var;
int u2(R<int> &r) { return r.ret(); }
int u3(R<long> &r) { return r.ret(); }
int u4 = f(1) + f(1L);
static_assert(sizeof(R<int>::N<int *>) == sizeof(int));
static_assert(sizeof(R<long>::N<int *>) == sizeof(int));
static_assert(R<int>::v<int *> == 2 && R<long>::v<int *> == 1);
static_assert(sizeof(dv<R<int>>().comp(1)) == sizeof(int));
static_assert(sizeof(dv<R<long>>().comp(1)) == sizeof(int));
static_assert(sizeof(R<int>::plain(1)) == sizeof(int));
static_assert(sizeof(R<long>::plain(1)) == sizeof(char));
