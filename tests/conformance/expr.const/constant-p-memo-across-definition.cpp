// [expr.const] (WP-4374): `__builtin_constant_p` of a forward-declared
// `extern const` variable, forward-declared `constexpr` object or function,
// or mid-initialization variable must not be memoised stale across points of
// definition. Once defined, the constant result takes effect (and may be
// memoised); variables that remain non-const or runtime-initialized stay 0.
//@ expect: compile-ok
//@ strict-diags
//@ std: c++23
#include <typeinfo>

// 1. Plain constexpr function reading a forward-declared `extern const int`.
extern const int L1;
constexpr bool f1() { return __builtin_constant_p(L1); }
static_assert(!f1());
static_assert(!f1());
const int L1 = 3;
static_assert(f1());
static_assert(f1());

// 2. `consteval` function template reading a forward-declared `extern const`.
extern const int L2;
template <int>
consteval bool g() {
  return __builtin_constant_p(L2);
}
static_assert(!g<0>());
const int L2 = 7;
static_assert(g<0>());
static_assert(g<0>());

// 3. Member function `h()` of a forward-declared `constexpr` object, called
// both directly and through a memoizable wrapper, plus static member function.
struct S {
  int x;
  constexpr bool h() const { return __builtin_constant_p(x); }
};
extern const S s1;
constexpr bool call_s1() { return s1.h(); }
static_assert(!call_s1());
static_assert(!s1.h());
constexpr S s1{42};
static_assert(call_s1());
static_assert(s1.h());

struct S2 {
  static const int k;
  static constexpr bool sm() { return __builtin_constant_p(k); }
  int x;
  constexpr bool h() const { return __builtin_constant_p(x); }
};
static_assert(!S2::sm());
const int S2::k = 9;
static_assert(S2::sm());

extern const S2 s2;
static_assert(!s2.h());
constexpr S2 s2{5};
static_assert(s2.h());

// `extern const S` later defined as non-`constexpr` `const S` (lax read in
// `__builtin_constant_p`).
extern const S s3;
constexpr bool call_s3() { return s3.h(); }
static_assert(!call_s3());
const S s3{5};
static_assert(call_s3());

// 4. Same-evaluation reuse of a provisional global before calling a
// memoizable function (second access hits `GState::Resolved`).
extern const int L4;
constexpr bool f4() { return __builtin_constant_p(L4); }
constexpr bool both4() {
  bool a = __builtin_constant_p(L4);
  bool b = f4();
  return a || b;
}
static_assert(!both4());
const int L4 = 11;
static_assert(f4());
static_assert(both4());

// 5. Nested memoizable calls.
extern const int L5;
constexpr bool inner5() { return __builtin_constant_p(L5); }
constexpr bool outer5() { return inner5(); }
static_assert(!outer5());
const int L5 = 13;
static_assert(inner5());
static_assert(outer5());

// 6. Pointer, reference, and class NTTP pointing to a forward-declared global.
extern const int L6;
constexpr const int *p6 = &L6;
constexpr bool f6() { return __builtin_constant_p(*p6); }
static_assert(!f6());
const int L6 = 17;
static_assert(f6());
static_assert(*p6 == 17);
static_assert(p6 == &L6);

extern const int L6r;
constexpr const int &r6 = L6r;
constexpr bool f6r() { return __builtin_constant_p(r6); }
static_assert(!f6r());
const int L6r = 19;
static_assert(f6r());
static_assert(r6 == 19);
static_assert(&r6 == &L6r);

struct Wrap {
  const int *p;
};
extern const int L6w;
template <Wrap W>
constexpr bool check6w() {
  return __builtin_constant_p(*W.p);
}
static_assert(!check6w<Wrap{&L6w}>());
const int L6w = 23;
static_assert(check6w<Wrap{&L6w}>());
static_assert(*Wrap{&L6w}.p == 23);

// 7. Non-integral `extern const double` (lax read in `__builtin_constant_p`).
extern const double D7;
constexpr bool f7() { return __builtin_constant_p(D7); }
static_assert(!f7());
const double D7 = 2.5;
static_assert(f7());

// 8. Forward-declared `constexpr` function defined later in the TU.
constexpr int foo8();
constexpr bool f8() { return __builtin_constant_p(foo8()); }
static_assert(!f8());
constexpr int foo8() { return 3; }
static_assert(f8());

// 9. Mid-initialization self-query (`flags::RESOLVING` placeholder).
extern const int L9;
constexpr bool f9() { return __builtin_constant_p(L9); }
const int L9 = f9() ? 1 : 2;
static_assert(L9 == 2);
static_assert(f9());

// 10. Already-defined constant (immediately true and memoizable).
const int K10 = 99;
constexpr bool f10() { return __builtin_constant_p(K10); }
static_assert(f10());
static_assert(f10());

// 11. Non-const, runtime-initialized, and transitive-before-definition
// variables remain non-constant after definition.
extern int R11;
constexpr bool fr11() { return __builtin_constant_p(R11); }
static_assert(!fr11());
int R11 = 1;
static_assert(!fr11());

int rt();
extern const int R12;
constexpr bool fr12() { return __builtin_constant_p(R12); }
static_assert(!fr12());
const int R12 = rt();
static_assert(!fr12());

extern const int A13;
const int B13 = A13;
constexpr bool fb13() { return __builtin_constant_p(B13); }
static_assert(!fb13());
const int A13 = 5;
static_assert(!fb13());

// 12. Address-only reference to an initializer-less `extern` global must keep
// enclosing pure calls memoised (M1).
extern int ExtReg14;
constexpr int fib_with_ext_addr(int n) {
  const int *p = &ExtReg14;
  if (p == nullptr)
    return -1;
  return n < 2 ? n : fib_with_ext_addr(n - 1) + fib_with_ext_addr(n - 2);
}
static_assert(fib_with_ext_addr(22) == 17711);

// 13. Virtual call through a forward-declared reference (q1).
namespace q1 {
struct B {
  constexpr virtual int f() const { return 1; }
};
struct D : B {
  constexpr int f() const override { return 2; }
};
extern const B &rb;
constexpr bool g() { return __builtin_constant_p(rb.f()); }
static_assert(!g());
constexpr D d{};
constexpr const B &rb = d;
static_assert(g());
static_assert(rb.f() == 2);
} // namespace q1

// 14. Address comparison of forward-declared references (q2).
namespace q2 {
extern const int &r1;
extern const int &r2;
constexpr bool g() { return __builtin_constant_p(&r1 == &r2); }
static_assert(!g());
constexpr int a = 1;
constexpr const int &r1 = a;
constexpr const int &r2 = a;
static_assert(g());
} // namespace q2

// 15. dynamic_cast and typeid on a forward-declared polymorphic reference (q3, q4).
namespace q3_q4 {
struct B {
  constexpr virtual ~B() {}
};
struct D : B {};
extern const B &rb;
constexpr bool g_dc() { return __builtin_constant_p(dynamic_cast<const D *>(&rb) != nullptr); }
constexpr bool g_ti() { return __builtin_constant_p(typeid(rb) == typeid(D)); }
static_assert(!g_dc());
static_assert(!g_ti());
constexpr D d{};
constexpr const B &rb = d;
static_assert(g_dc());
static_assert(g_ti());
} // namespace q3_q4

// 16. Pointer arithmetic on a forward-declared array of unknown bound (q6).
namespace q6 {
extern const int arr[];
constexpr bool g() { return __builtin_constant_p((arr + 2) != nullptr); }
constexpr bool before = g();
constexpr int arr[] = {1, 2, 3};
static_assert(before || !before);
static_assert(g());
} // namespace q6

// 17. Thawed pointer and reference to an object under construction (q7, q9).
namespace q7 {
struct S {
  int a;
  constexpr S();
};
extern const S s;
constexpr const S *ps = &s;
constexpr int f() { return ps->a; }
constexpr S::S() : a(1) {
  int t = f();
  a = 2 + (t - t);
}
constexpr S s;
static_assert(s.a == 2);
static_assert(f() == 2);
} // namespace q7

namespace q9 {
struct S {
  int a;
  constexpr S();
};
extern const S s;
constexpr const S &rs = s;
constexpr int f() { return rs.a; }
constexpr S::S() : a(1) {
  int t = f();
  a = 2 + (t - t);
}
constexpr S s;
static_assert(s.a == 2);
static_assert(f() == 2);
} // namespace q9

// 18. Nested caller around speculative virtual-call trial (q19).
namespace q19 {
struct B {
  constexpr virtual int f() const { return 1; }
};
struct D : B {
  constexpr int f() const override { return 2; }
};
extern const B &rb;
constexpr int g() { return __builtin_constant_p(rb.f() == 2) ? 10 : 20; }
constexpr int k(int n) { return g() + n; }
static_assert(k(0) == 20);
constexpr D d{};
constexpr const B &rb = d;
static_assert(k(0) == 10);
} // namespace q19

// 19. Forward-declared and mid-initialization union reads (p27).
namespace p27 {
union U {
  int a;
  float b;
};
extern const U u1;
constexpr bool f1() { return __builtin_constant_p(u1.a); }
static_assert(!f1());
constexpr U u1{.a = 7};
static_assert(f1());
static_assert(u1.a == 7);

extern const U u2;
constexpr bool f2() { return __builtin_constant_p(u2.a); }
constexpr U u2 = f2() ? U{.a = 1} : U{.a = 2};
static_assert(u2.a == 2);
static_assert(f2());
} // namespace p27

// 20. Ordinary failing trials inside variable initializers and after touching
// non-const globals (r4 M1; exact memo-hit assertions at N=32/30 live in
// `crates/kiln_driver/tests/oven_eval_mode.rs`).
namespace m1_memo {
int rt();
int g;
extern int eg;

constexpr int fib_trial(int n) {
  if (__builtin_constant_p(rt()))
    return -1;
  return n < 2 ? n : fib_trial(n - 1) + fib_trial(n - 2);
}
constexpr int fib_var = fib_trial(12);
static_assert(fib_var == 144);

constexpr bool ptr_in_range(const int *p, const int *lo, const int *hi) {
  if (__builtin_constant_p(lo <= p && p < hi))
    return lo <= p && p < hi;
  return false;
}
constexpr int fib_range(int n) {
  int a = 0, b = 1;
  if (ptr_in_range(&a, &b, &b + 1))
    return -1;
  return n < 2 ? n : fib_range(n - 1) + fib_range(n - 2);
}
constexpr int range_var = fib_range(12);
static_assert(range_var == 144);

constexpr int fib_nonconst(int n) {
  const int *p = &g;
  const int *q = &eg;
  if (p == q || __builtin_constant_p(rt()))
    return -1;
  return n < 2 ? n : fib_nonconst(n - 1) + fib_nonconst(n - 2);
}
static_assert(fib_nonconst(12) == 144);
} // namespace m1_memo

// 21. Forward-declared non-const arrays of unknown bound gain their bound at
// definition (r5 H1: plain, memoised wrapper, thawed pointer, class-type).
namespace h1_incomplete_array {
extern int arr1[];
constexpr bool g1() { return __builtin_constant_p((arr1 + 2) != nullptr); }
constexpr bool before1 = g1();
int arr1[] = {1, 2, 3};
static_assert(before1 || !before1);
static_assert(g1());

extern int arr2[];
constexpr bool g2() { return __builtin_constant_p((arr2 + 2) != nullptr); }
constexpr int w2(int n) { return n == 0 ? (g2() ? 1 : 0) : w2(n - 1); }
constexpr int before2 = w2(3);
int arr2[] = {1, 2, 3};
static_assert(before2 == 0 || before2 == 1);
static_assert(w2(3) == 1);

extern int arr3[];
constexpr int *pa3 = arr3;
constexpr bool g3() { return __builtin_constant_p((pa3 + 2) != nullptr); }
constexpr bool before3 = g3();
int arr3[] = {1, 2, 3};
static_assert(before3 || !before3);
static_assert(g3());

struct C {
  int x;
};
extern C arr4[];
constexpr bool g4() { return __builtin_constant_p((arr4 + 2) != nullptr); }
constexpr bool before4 = g4();
C arr4[] = {{1}, {2}, {3}};
static_assert(before4 || !before4);
static_assert(g4());
} // namespace h1_incomplete_array
