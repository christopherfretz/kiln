// [over.over]/1, /3, [temp.deduct.funcaddr]/2, [dcl.spec.auto], [temp.inst]/5,
// /11, [expr.const]/18-20: a function template-id whose sole early
// specialization has an undeduced placeholder return type (`auto`,
// `decltype(auto)`, `auto&`, constrained `C auto`) stays unresolved until a
// target type arrives or a no-target context resolves it late. Retargeting it
// to another overload (or failing parameter matching in SFINAE) must not
// instantiate the early candidate's body, while no-target contexts still
// deduce its return type and resolve to the early specialization.
//@ expect: run
//@ stdout: 222222227121121121112
extern "C" int printf(const char*, ...);

template<class T> concept Any = true;
consteval int ce_only(int x) { return x; }

static int g_ref = 2;

namespace A {
template<class T> constexpr auto h(T) {
  static_assert(sizeof(T) == 0);
  return 1;
}
template<class T> auto rt_h(T) {
  static_assert(sizeof(T) == 0);
  return 1;
}
template<class T> constexpr decltype(auto) dh(T) {
  static_assert(sizeof(T) == 0);
  return 1;
}
template<class T> auto& rh(T) {
  static_assert(sizeof(T) == 0);
  return g_ref;
}
template<class T> constexpr Any auto ch(T) {
  static_assert(sizeof(T) == 0);
  return 1;
}
template<class T> constexpr auto ok_h(T) { return 1; }
template<class T> auto ok_rt(T x) { return x + 10; }
template<class T> consteval auto ce_h(T) { return 1; }
template<class T> constexpr auto esc_h(T x) { return ce_only(x); }
template<class T> auto undef_h(T);
}  // namespace A

namespace B {
template<class T, class U> constexpr auto h(T, U) { return 2; }
template<class T, class U> auto rt_h(T, U) { return 2; }
template<class T, class U> constexpr decltype(auto) dh(T, U) { return 2; }
template<class T, class U> auto& rh(T, U) { return g_ref; }
template<class T, class U> constexpr Any auto ch(T, U) { return 2; }
template<class T, class U> constexpr auto ok_h(T, U) { return 2; }
template<class T, class U> auto ok_rt(T x, U y) { return x + int(y) + 20; }
template<class T, class U> constexpr auto ce_h(T, U) { return 2; }
template<class T, class U> constexpr auto esc_h(T, U) { return 2; }
template<class T, class U> auto undef_h(T, U) { return 2; }
}  // namespace B

using namespace A;
using namespace B;

// Top-level constexpr init, non-constexpr init, decltype(auto), auto&, C auto.
constexpr int (*hp)(int, long) = &h<int>;
static_assert(hp(1, 2L) == 2);
int (*rt_hp)(int, long) = &rt_h<int>;
constexpr int (*dhp)(int, long) = &dh<int>;
static_assert(dhp(1, 2L) == 2);
int& (*rhp)(int, long) = &rh<int>;
constexpr int (*chp)(int, long) = &ch<int>;
static_assert(chp(1, 2L) == 2);

// Inside function templates (non-dependent &h<int> and dependent &h<T>).
template<class P> constexpr P use_h() {
  P p = &h<int>;
  return p;
}
template<class T, class P> constexpr P use_ht() {
  P p = &h<T>;
  return p;
}
template<class P> constexpr P use_ok() {
  P p = &ok_h<int>;
  return p;
}
static_assert(use_h<int (*)(int, long)>()(1, 2L) == 2);
static_assert(use_ht<int, int (*)(int, long)>()(1, 2L) == 2);
static_assert(use_ok<int (*)(int, long)>()(1, 2L) == 2);
static_assert(use_ok<int (*)(int)>()(1) == 1);

// Casts, call argument, return, reference binding, assignment, NTTP, NSDMI,
// mem-initializer, default argument, aggregate init, overloaded callee.
static_assert(static_cast<int (*)(int, long)>(&h<int>)(1, 2L) == 2);
static_assert(((int (*)(int, long))&h<int>)(1, 2L) == 2);
constexpr int take_fn(int (*p)(int, long)) { return p(1, 2L); }
static_assert(take_fn(&h<int>) == 2);
constexpr int (*ret_fn())(int, long) { return &h<int>; }
static_assert(ret_fn()(1, 2L) == 2);
constexpr int (&href)(int, long) = h<int>;
static_assert(href(1, 2L) == 2);
constexpr int assign_test() {
  int (*p)(int, long) = nullptr;
  p = &h<int>;
  return p(1, 2L);
}
static_assert(assign_test() == 2);

template<int (*P)(int, long)> struct Tag {
  static constexpr int v = P(1, 2L);
};
static_assert(Tag<&h<int>>::v == 2);

struct Holder {
  int (*p)(int, long) = &h<int>;
};
struct HolderCtor {
  int (*p)(int, long);
  constexpr HolderCtor() : p(&h<int>) {}
};
constexpr Holder h_nsdmi{};
constexpr Holder h_agg{&h<int>};
constexpr HolderCtor h_mem{};
static_assert(h_nsdmi.p(1, 2L) == 2);
static_assert(h_agg.p(1, 2L) == 2);
static_assert(h_mem.p(1, 2L) == 2);

constexpr int take_def(int (*p)(int, long) = &h<int>) { return p(1, 2L); }
static_assert(take_def() == 2);

constexpr int take_ovl(int (*p)(int, long)) { return p(1, 2L); }
constexpr int take_ovl(double (*)(double)) { return 99; }
static_assert(take_ovl(&h<int>) == 2);

// Single template with default template argument retargeted to a different spec.
template<class T, class U = char> constexpr auto def_h(T, U = {}) {
  static_assert(sizeof(U) > 1);
  return 7;
}
constexpr int (*def_p)(int, long) = &def_h<int>;
static_assert(def_p(1, 2L) == 7);

// Single template parameter-mismatch SFINAE must not instantiate body.
template<class T> auto single_bad(T) {
  static_assert(sizeof(T) == 0);
  return 1;
}
template<class T>
constexpr auto sfinae_probe(int) -> decltype(static_cast<int (*)(T)>(&single_bad<int>), 1) {
  return 1;
}
template<class T> constexpr int sfinae_probe(...) { return 0; }
static_assert(sfinae_probe<double>(0) == 0);

// Member function templates (static, non-static, implicit-this static).
struct S {
  template<class T> static constexpr auto sf(T) {
    static_assert(sizeof(T) == 0);
    return 1;
  }
  template<class T, class U> static constexpr auto sf(T, U) { return 2; }

  template<class T> constexpr auto mf(T) const {
    static_assert(sizeof(T) == 0);
    return 1;
  }
  template<class T, class U> constexpr auto mf(T, U) const { return 2; }

  template<class T> constexpr auto ok_m(T) const { return 1; }
  template<class T, class U> constexpr auto ok_m(T, U) const { return 2; }

  constexpr int use_implicit_sf() const {
    int (*p)(int, long) = &sf<int>;
    return p(1, 2L);
  }
};
constexpr int (*sf_p)(int, long) = &S::sf<int>;
constexpr int (S::*mf_p)(int, long) const = &S::mf<int>;
constexpr S s_obj{};
static_assert(sf_p(1, 2L) == 2);
static_assert((s_obj.*mf_p)(1, 2L) == 2);
static_assert(s_obj.use_implicit_sf() == 2);

// consteval, escalated constexpr, and forward-declared undefined auto retargets.
constexpr int (*ce_p)(int, long) = &ce_h<int>;
constexpr int (*esc_p)(int, long) = &esc_h<int>;
int (*undef_p)(int, long) = &undef_h<int>;
static_assert(ce_p(1, 2L) == 2);
static_assert(esc_p(1, 2L) == 2);

// Single template and multi-template no-target contexts must still deduce and
// resolve to the sole early specialization.
template<class T> constexpr auto solo_h(T) { return 1; }
constexpr auto solo_p = &solo_h<int>;
static_assert(__is_same(decltype(solo_p), int (*const)(int)));
static_assert(solo_p(1) == 1);

constexpr auto ok_p = &ok_h<int>;
static_assert(__is_same(decltype(ok_p), int (*const)(int)));
static_assert(ok_p(1) == 1);

const auto& ok_ref = ok_h<int>;
static_assert(__is_same(decltype(ok_ref), int (&)(int)));

constexpr decltype(auto) ok_da = &ok_h<int>;
static_assert(__is_same(decltype(ok_da), int (*const)(int)));

constexpr auto ok_auto_ret() { return &ok_h<int>; }
constexpr decltype(auto) ok_da_ret() { return &ok_h<int>; }
static_assert(__is_same(decltype(ok_auto_ret()), int (*)(int)));
static_assert(__is_same(decltype(ok_da_ret()), int (*)(int)));
static_assert(ok_auto_ret()(1) == 1);
static_assert(ok_da_ret()(1) == 1);

constexpr auto ok_auto_cast = auto(&ok_h<int>);
static_assert(ok_auto_cast(1) == 1);

static_assert(sizeof(&ok_h<int>) == sizeof(void*));
static_assert(__is_same(decltype(&ok_h<int>), int (*)(int)));
static_assert(noexcept(&ok_h<int>));
static_assert(requires { &ok_h<int>; });
static_assert((&ok_h<int>)(1) == 1);
static_assert((true ? &ok_h<int> : nullptr)(1) == 1);
static_assert(((&ok_h<int>) ? 1 : 2) == 1);
static_assert(!(&ok_h<int> == nullptr));
static_assert(!!(&ok_h<int>));

constexpr bool ok_bool_init = &ok_h<int>;
static_assert(ok_bool_init);
constexpr bool ok_bool_cast = static_cast<bool>(&ok_h<int>);
static_assert(ok_bool_cast);

template<auto P> struct AutoTag {
  static constexpr int v = P(1);
};
static_assert(AutoTag<&ok_h<int>>::v == 1);

template<class P> constexpr int take_deduced(P p) { return p(1); }
static_assert(take_deduced(&ok_h<int>) == 1);

constexpr auto ok_mp = &S::ok_m<int>;
static_assert(__is_same(decltype(ok_mp), int (S::*const)(int) const));
static_assert((s_obj.*ok_mp)(1) == 1);

void take_bool(bool) {}
void take_var(...) {}
void exercise_notarget() {
  (void)&ok_h<int>;
  static_cast<void>(&ok_h<int>);
  &ok_h<int>;
  if (&ok_h<int>) {}
  bool b = false;
  b = &ok_h<int>;
  take_bool(&ok_h<int>);
  take_var(&ok_h<int>);
  void* vp = reinterpret_cast<void*>(&ok_h<int>);
  (void)vp;
  (void)b;
}

int main() {
  exercise_notarget();
  printf("%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d\n",
         hp(1, 2L),
         rt_hp(1, 2L),
         dhp(1, 2L),
         rhp(1, 2L),
         chp(1, 2L),
         use_h<int (*)(int, long)>()(1, 2L),
         use_ht<int, int (*)(int, long)>()(1, 2L),
         sf_p(1, 2L),
         def_p(1, 2L),
         solo_p(1),
         (s_obj.*mf_p)(1, 2L),
         ok_p(1),
         ok_ref(1),
         ce_p(1, 2L),
         ok_auto_ret()(1),
         ok_da_ret()(1),
         esc_p(1, 2L),
         (&ok_h<int>)(1),
         (s_obj.*ok_mp)(1),
         ok_auto_cast(1),
         undef_p(1, 2L));
}
