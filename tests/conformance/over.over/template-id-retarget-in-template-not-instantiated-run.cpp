// [over.over]/1, /3, [temp.inst]/5: an early-resolved function template-id
// `&f<int>` (both inside a template body and at top level, for constexpr and
// non-constexpr functions, free templates, member templates, casts, calls,
// returns, and NTTPs) must not instantiate the early specialization's
// definition when retargeted to another overload. A non-retargeted `&g<int>`
// is still odr-used and instantiated.
//@ expect: run
//@ stdout: 22222222712211123
extern "C" int printf(const char*, ...);

namespace A {
template<class T> constexpr int f(T) {
  static_assert(sizeof(T) == 0);
  return 1;
}
template<class T> int rt_f(T) {
  static_assert(sizeof(T) == 0);
  return 1;
}
template<class T> constexpr int g(T) { return 1; }
template<class T> int rt_g(T x) { return x + 10; }
}
namespace B {
template<class T, class U> constexpr int f(T, U) { return 2; }
template<class T, class U> int rt_f(T, U) { return 2; }
template<class T, class U> constexpr int g(T, U) { return 2; }
template<class T, class U> int rt_g(T x, U y) { return x + int(y) + 20; }
}
using namespace A;
using namespace B;

template<class P> constexpr P use_f() {
  P p = &f<int>;
  return p;
}
template<class P> P use_rt_f() {
  P p = &rt_f<int>;
  return p;
}
template<class P> constexpr P use_g() {
  P p = &g<int>;
  return p;
}
template<class P> P use_rt_g() {
  P p = &rt_g<int>;
  return p;
}

// Template retargeting (constexpr).
static_assert(use_f<int (*)(int, long)>()(1, 2L) == 2);

// Non-template retargeting (constexpr init, static_cast, call arg, return, NTTP).
constexpr int (*p_direct)(int, long) = &f<int>;
static_assert(p_direct(1, 2L) == 2);
static_assert(static_cast<int (*)(int, long)>(&f<int>)(1, 2L) == 2);

constexpr int call_retarget(int (*p)(int, long)) { return p(1, 2L); }
static_assert(call_retarget(&f<int>) == 2);

constexpr int (*ret_retarget())(int, long) { return &f<int>; }
static_assert(ret_retarget()(1, 2L) == 2);

template<int (*P)(int, long)> struct Tag {
  static constexpr int v = P(1, 2L);
};
static_assert(Tag<&f<int>>::v == 2);

// Member function templates (static and non-static).
struct S {
  template<class T> static constexpr int sf(T) {
    static_assert(sizeof(T) == 0);
    return 1;
  }
  template<class T, class U> static constexpr int sf(T, U) { return 2; }
  template<class T> constexpr int mf(T) const {
    static_assert(sizeof(T) == 0);
    return 1;
  }
  template<class T, class U> constexpr int mf(T, U) const { return 2; }
};
template<class P> constexpr P use_sf() {
  P p = &S::sf<int>;
  return p;
}
template<class P> constexpr P use_mf() {
  P p = &S::mf<int>;
  return p;
}
static_assert(use_sf<int (*)(int, long)>()(1, 2L) == 2);
constexpr S s_obj{};
static_assert((s_obj.*use_mf<int (S::*)(int, long) const>())(1, 2L) == 2);

// Single template with default template argument retargeted to a different spec.
template<class T, class U = char> constexpr int def_f(T, U) {
  static_assert(sizeof(U) > 1);
  return 7;
}
template<class P> constexpr P use_def() {
  P p = &def_f<int>;
  return p;
}
static_assert(use_def<int (*)(int, long)>()(1, 2L) == 7);

// Non-retargeted + retargeted in both orders and in the same full-expression.
static_assert(use_g<int (*)(int, long)>()(1, 2L) == 2);
static_assert(use_g<int (*)(int)>()(1) == 1);
constexpr int pair1(int (*p1)(int), int (*p2)(int, long)) {
  return p1(1) * 10 + p2(1, 2L);
}
constexpr int pair2(int (*p1)(int, long), int (*p2)(int)) {
  return p1(1, 2L) * 10 + p2(1);
}
static_assert(pair1(&g<int>, &g<int>) == 12);
static_assert(pair2(&g<int>, &g<int>) == 21);

int main() {
  int r1 = use_f<int (*)(int, long)>()(1, 2L);
  int r2 = use_rt_f<int (*)(int, long)>()(1, 2L);
  int r3 = p_direct(1, 2L);
  int r4 = static_cast<int (*)(int, long)>(&f<int>)(1, 2L);
  int r5 = call_retarget(&f<int>);
  int r6 = ret_retarget()(1, 2L);
  int r7 = use_sf<int (*)(int, long)>()(1, 2L);
  int r8 = (s_obj.*use_mf<int (S::*)(int, long) const>())(1, 2L);
  int r9 = use_def<int (*)(int, long)>()(1, 2L);
  int r10 = pair1(&g<int>, &g<int>);
  int r11 = pair2(&g<int>, &g<int>);
  int r12 = use_rt_g<int (*)(int)>()(1);
  int r13 = use_rt_g<int (*)(int, long)>()(1, 2L);
  printf("%d%d%d%d%d%d%d%d%d%d%d%d%d\n", r1, r2, r3, r4, r5, r6, r7, r8, r9,
         r10, r11, r12, r13);
}
