// [over.call.func], [over.over]: a call whose callee is unary `&` applied to
// an overload set or function template name (possibly parenthesized) resolves
// the overload set against the call's arguments, including in constexpr,
// consteval, and dependent template contexts.
//@ std: c++23
//@ expect: run

constexpr int f(int x) { return x + 10; }
constexpr int f(double) { return 20; }

constexpr int df(int x, int y = 5) { return x + y; }
constexpr int df(double) { return 30; }

template <class T> constexpr T t(T x) { return x * 3; }

template <class T> constexpr int ot(T *) { return 100; }
template <class T, class U> constexpr int ot(T x, U y) { return x + y; }

constexpr int mix(int x) { return x + 1; }
template <class T> constexpr int mix(T) { return 50; }

namespace N {
constexpr int nf(int x) { return x + 40; }
constexpr int nf(double) { return 60; }
} // namespace N

struct S {
  static constexpr int sf(int x) { return x + 70; }
  static constexpr int sf(double) { return 80; }
  static constexpr int mixed(int x) { return x + 90; }
  int mixed(double) { return -1; }
  constexpr int ef(this S, int x) { return x + 110; }
  constexpr int ef(this S, double) { return 120; }
  template <class T> static constexpr int st(T *) { return 130; }
  template <class T, class U> static constexpr int st(T x, U y) { return x * 10 + y; }

  constexpr int go() { return (&sf)(1) + (&S::sf)(2) + (&mixed)(3); }
  constexpr int go_ef() { return (&S::ef)(*this, 4); }
};

consteval int cf(int x) { return x + 200; }
consteval int cf(double) { return 250; }

template <class T> consteval T ct(T x) { return x + 300; }

template <class T> constexpr int esc(T x) { return (&cf)(x); }

template <class T> constexpr auto call_f(T x) { return (&f)(x); }
template <class T> constexpr auto call_t(T x) { return (&t)(x); }
template <class T> constexpr auto call_tid(T x) { return (&t<T>)(x); }
template <class T> constexpr auto call_ot(T x) { return (&ot<T>)(x, 2); }
template <class C, class T> constexpr auto call_q(T x) { return (&C::sf)(x); }
template <class C, class T> constexpr auto call_qtid(T x) {
  return (&C::template st<T>)(x, 3);
}

template <class T> struct CS {
  static constexpr T sf(T x) { return x + 400; }
  int sf(double) { return -1; }
  constexpr int go(T x) { return (&sf)(x) + (&CS::sf)(x); }
};

static_assert((&f)(1) == 11);
static_assert(((&f))(1.5) == 20);
static_assert((&(f))(2) == 12);
static_assert(((&(f)))(3) == 13);
static_assert((&df)(1) == 6);
static_assert((&t)(2) == 6);
static_assert((&t<int>)(3) == 9);
static_assert((&(t<int>))(4) == 12);
static_assert((&ot<int>)(1, 2) == 3);
static_assert((&mix)(1) == 2);
static_assert((&mix)(1.5) == 50);
static_assert((&mix<int>)(1) == 50);
static_assert((&N::nf)(5) == 45);
static_assert((&S::sf)(6) == 76);
static_assert(S{}.go() == 71 + 72 + 93);
static_assert((&S::ef)(S{}, 4) == 114);
static_assert(S{}.go_ef() == 114);
static_assert((&cf)(4) == 204);
static_assert((&cf)(1.5) == 250);
static_assert((&ct)(4) == 304);
static_assert((&ct<int>)(5) == 305);
static_assert(esc(6) == 206);
static_assert(call_f(1) == 11);
static_assert(call_f(1.5) == 20);
static_assert(call_t(7) == 21);
static_assert(call_tid(8) == 24);
static_assert(call_ot(9) == 11);
static_assert(call_q<S>(5) == 75);
static_assert(call_qtid<S>(4) == 43);
static_assert(CS<int>{}.go(5) == 810);

constexpr auto lam = [](auto x) { return (&cf)(x); };
static_assert(lam(7) == 207);
static_assert(lam(2.5) == 250);

int main() {
  S s{};
  CS<int> cs{};
  if ((&f)(1) != 11) return 1;
  if (((&f))(1.5) != 20) return 2;
  if ((&(f))(2) != 12) return 3;
  if ((&df)(1) != 6) return 4;
  if ((&t)(2) != 6) return 5;
  if ((&t<int>)(3) != 9) return 6;
  if ((&ot<int>)(1, 2) != 3) return 7;
  if ((&mix)(1) != 2 || (&mix)(1.5) != 50) return 8;
  if ((&N::nf)(5) != 45) return 9;
  if ((&S::sf)(6) != 76 || s.go() != 236) return 10;
  if ((&S::ef)(s, 4) != 114 || s.go_ef() != 114) return 11;
  if ((&cf)(4) != 204 || (&ct)(4) != 304 || (&ct<int>)(5) != 305) return 12;
  if (esc(6) != 206 || lam(7) != 207) return 13;
  if (call_f(1) != 11 || call_f(1.5) != 20) return 14;
  if (call_t(7) != 21 || call_tid(8) != 24 || call_ot(9) != 11) return 15;
  if (call_q<S>(5) != 75 || call_qtid<S>(4) != 43 || cs.go(5) != 810) return 16;
  return 0;
}
