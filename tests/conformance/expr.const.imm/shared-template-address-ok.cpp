// [expr.const]/18-20, [expr.const.imm], [over.over], [expr.context]/1:
// negative controls for shared immediate-function references in templates:
// unevaluated operands, consteval enclosing templates, constant-evaluated
// immediate-escalating templates, arguments of immediate invocations, direct
// constant calls, static_assert, retargeted non-root template-ids, and
// non-escalating constexpr specializations must all be accepted.
//@ expect: compile-ok
consteval int sq(int x) { return x * x; }
int g;
template<class T> constexpr int a_bad(T) { return sq(g); }
template<class T> constexpr int a_param(T x) { return sq(x); }
template<class T> constexpr int a_ok(T x) { return x + 1; }
template<class T> constexpr int ovl(T) { return sq(g); }
template<class T, class U> constexpr int ovl(T, U) { return 2; }
constexpr void noop() {}

consteval int ignore_fn(int (*)(int)) { return 42; }
consteval int ignore_fn_dep(int (*)(int), int x) { return x; }
consteval int apply(int (*f)(int), int x) { return f(x); }
void take_pair(int (*)(int, long));

// 1. Unevaluated operands (sizeof, decltype, noexcept) must not diagnose.
template<class P> void in_uneval() {
  (void)sizeof(&a_bad<int>);
  (void)sizeof((noop(), &a_bad<int>));
  using T1 = decltype(&a_bad<int>);
  using T2 = decltype((noop(), &a_bad<int>));
  bool b1 = noexcept(&a_bad<int>);
  bool b2 = noexcept((noop(), &a_bad<int>));
  (void)(T1)nullptr;
  (void)(T2)nullptr;
  (void)b1;
  (void)b2;
}

// 2. Inside a consteval function template (immediate function context).
template<class P> consteval int ce_wrap(int x) {
  int (*p)(int) = (noop(), &a_param<int>);
  return p(x);
}

// 3. Inside an immediate-escalating constexpr template evaluated constantly.
template<class P> constexpr int esc_wrap(int x) {
  int (*p)(int) = (noop(), &a_param<int>);
  return p(x);
}

// 4. Inside non-dependent and dependent immediate invocations.
template<class P> void in_imm_nondep() {
  int r1 = ignore_fn(&a_bad<int>);
  int r2 = ignore_fn((noop(), &a_bad<int>));
  int r3 = apply((noop(), &a_param<int>), 6);
  (void)r1;
  (void)r2;
  (void)r3;
}
template<class P> void in_imm_dep() {
  int r1 = ignore_fn_dep(&a_bad<int>, P{});
  (void)r1;
}

// 5. Direct and address-of constant calls to immediate functions and escalated
// template specializations (shared and non-template), plus constant-initialized
// static/const variables using `(*&c)(1)` / `(**&c)(1)` ([expr.const]/15-20).
consteval int id_ce(int x) { return x; }
struct StaticCe {
  static consteval int m(int x) { return x; }
};
template<class T> struct ClassEsc {
  static constexpr int m(T x) { return sq(x); }
};
int glob_addr = (&id_ce)(1);
int glob_deref = (*&id_ce)(1);
int glob_deref2 = (**&id_ce)(1);
int non_template_addr_calls() {
  int r1 = (&id_ce)(1);
  int r2 = ((&id_ce))(1);
  int r3 = (&(id_ce))(1);
  int r4 = (&StaticCe::m)(1);
  int r5 = (&ClassEsc<int>::m)(3);
  const int r6 = (*&id_ce)(1);
  static int r7 = (*&id_ce)(1);
  return r1 + r2 + r3 + r4 + r5 + r6 + r7;
}
template<class P> int uninst_addr_ce() { return (&id_ce)(1); }
template<class P> void direct_call() {
  int r1 = a_param<int>(3);
  int r2 = (&a_param<int>)(3);
  int r3 = ((&a_param<int>))(3);
  int r4 = (&(a_param<int>))(3);
  (void)r1;
  (void)r2;
  (void)r3;
  (void)r4;
}

// 6. Manifestly constant-evaluated static_assert.
template<class P> void in_static_assert() {
  static_assert(&a_bad<int> != nullptr);
}

// 7. Retargeted non-root template-id must not instantiate or escalate ovl(T).
template<class P> void retargeted_non_root() {
  int (*p)(int, long) = (noop(), static_cast<int (*)(int, long)>(&ovl<int>));
  take_pair(&ovl<int>);
  (void)p;
}

// 8. Non-escalating constexpr template specialization.
template<class P> void non_escalating() {
  int (*p1)(int) = &a_ok<int>;
  int (*p2)(int) = (noop(), &a_ok<int>);
  (void)p1;
  (void)p2;
}

template void in_uneval<int>();
static_assert(ce_wrap<int>(5) == 25);
static_assert(esc_wrap<int>(4) == 16);
template void in_imm_nondep<int>();
template void in_imm_dep<int>();
template void direct_call<int>();
template void in_static_assert<int>();
template void retargeted_non_root<int>();
template void non_escalating<int>();
