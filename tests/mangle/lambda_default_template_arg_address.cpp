// Mangling differential: lambdas in default template arguments of function
// templates taken by address or converted across [over.over] contexts
// ([temp.param]/10, [expr.prim.lambda.closure]/2, [temp.deduct.funcaddr],
// Itanium ABI §5.1.8; spec/sema-lambda.md §3.5, WP-4899).
// Every substitution of a default template argument containing a lambda yields
// a distinct closure type and therefore a distinct specialization, so the
// perform step's resolution determines the emitted discriminator. clang 19 and
// 22 agree on every symbol here.

using FP = int (*)(int);
using FR = int (&)(int);
struct Agg {
  FP p;
};
void sink_fp(FP);
void sink_fr(FR);
template <class F> void sink_ded(F);
template <FP F> int call_fp() { return F(1); }
template <auto F> int call_auto() { return F(1); }

// Global scope: plain, auto, and decltype(auto) return types, explicit & deduced.
inline auto sib_before = [] { return 1; };
template <class T, class U = decltype([] {})> int g_plain(T) { return 1; }
template <class T, class U = decltype([] {})> auto g_auto(T) { return 2; }
template <class T, class U = decltype([] {})> decltype(auto) g_dauto(T x) { return x; }
inline auto sib_after = [] { return 2; };

int (*gp_exp)(int) = &g_plain<int>;
int (*gp_ded)(int) = &g_plain;
int (*gp_dbl)(double) = &g_plain<double>;
auto gp_auto = &g_plain<int>;
int (*ga_exp)(int) = &g_auto<int>;
int (*gda_exp)(int) = &g_dauto<int>;

// Multiple default lambdas and NTTP lambda default.
template <class T, class U = decltype([] {}), class V = decltype([] {})>
int g_two(T) {
  return 3;
}
template <class T, auto F = [] { return 4; }> int g_nttp(T) { return F(); }
int (*gtwo_i)(int) = &g_two<int>;
int (*gtwo_d)(double) = &g_two<double>;
int (*gnttp_i)(int) = &g_nttp<int>;

// Indirect alias-wrapped default lambda.
template <class T> using Fresh = decltype([] {});
template <class T, class U = Fresh<T>> int g_alias(T) { return 5; }
int (*galias_i)(int) = &g_alias<int>;

// Sibling class template default arg shares the TU numbering stream.
template <class T, class U = decltype([] {})> struct SibClass {
  static int f() { return 6; }
};

// Namespaced templates and retargeted overload sets.
namespace A {
template <class T, class U = decltype([] {})> auto h(T) { return 1; }
} // namespace A
namespace B {
template <class T, class U, class V = decltype([] {})>
constexpr auto h(T, U) {
  return 2;
}
} // namespace B
namespace SameNs {
template <class T, class U = decltype([] {})> int h(T) { return 1; }
template <class T, class U, class V = decltype([] {})> int h(T, U) { return 2; }
} // namespace SameNs

constexpr int (*b_direct)(int, long) = &B::h<int, long>;

namespace Retarget {
using namespace A;
using namespace B;
constexpr int (*hp_retarget)(int, long) = &h<int>;
int (*hp_same)(int, long) = &SameNs::h<int>;
} // namespace Retarget

// Member function templates (static, non-static, class template member).
struct M {
  template <class T, class U = decltype([] {})> static int sm(T) { return 7; }
  template <class T, class U = decltype([] {})> int nsm(T) { return 8; }
  int (*from_inside())(int) {
    int (*p)(int) = &sm<int>;
    return p;
  }
};
template <class X> struct TM {
  template <class T, class U = decltype([] {})> static int sm(T) { return 9; }
};

int (*m_sm1)(int) = &M::sm<int>;
int (*m_sm2)(double) = &M::sm;
int (M::*m_nsm1)(int) = &M::nsm<int>;
int (M::*m_nsm2)(double) = &M::nsm;
int (*tm_sm1)(int) = &TM<int>::sm<int>;
int (*tm_sm2)(double) = &TM<int>::sm<double>;

// Non-template preferred over template (still deduces template in check+perform).
namespace Pref {
template <class T, class U = decltype([] {})> int p(T) { return 1; }
int p(int);
int (*p1)(int) = &p;
int (*p2)(double) = &p;
} // namespace Pref

// Context matrix (explicit and deduced).
namespace Ctx {
template <class T, class U = decltype([] {})> int f(T) { return 1; }
template <class T, class U = decltype([] {})> auto fa(T) { return 2; }

FP ret_exp() { return &f<int>; }
FP ret_ded() { return &f; }

int run_all() {
  (void)&f<int>;
  FP c1 = &f<int>;
  FP c2(&f<int>);
  FP c3{&f<int>};
  FR c4 = f<int>;
  const FP &c5 = &f<int>;
  auto c6 = &f<int>;
  auto *c7 = &f<int>;
  auto &c8 = f<int>;
  FP c9 = nullptr;
  c9 = &f<int>;
  sink_fp(&f<int>);
  ::sink_fp(&f<int>);
  sink_fr(f<int>);
  sink_ded(&f<int>);
  auto c10 = static_cast<FP>(&f<int>);
  auto c11 = (FP)&f<int>;
  auto c12 = FP(&f<int>);
  auto &c13 = static_cast<FR>(f<int>);
  auto *c14 = new auto(&fa<int>);
  FP d1 = &f;
  FP d2{&f};
  FR d3 = f;
  const FP &d4 = &f;
  sink_fp(&f);
  auto d5 = static_cast<FP>(&f);
  int r = c1(1) + c2(1) + c3(1) + c4(1) + c5(1) + c6(1) + (*c7)(1) + c8(1) + c9(1)
        + c10(1) + c11(1) + c12(1) + c13(1) + (*c14)(1) + d1(1) + d2(1) + d3(1)
        + d4(1) + d5(1) + f<int>(1) + f(1) + fa<int>(1) + call_fp<&f<int>>()
        + call_fp<&f>() + call_auto<&fa<int>>() + ret_exp()(1) + ret_ded()(1);
  delete c14;
  return r;
}
} // namespace Ctx

// Default function arguments and default member initializers.
namespace DefaultArgs {
template <class T, class U = decltype([] {})> int h(T) { return 1; }

int dfl_exp(FP p = &h<int>) { return p(1); }
int dfl_ded(FP p = &h) { return p(1); }
int dfl_cref(const FP &p = &h<int>) { return p(1); }
int dfl_cref_ded(const FP &p = &h) { return p(1); }
int dfl_rref(FP &&p = &h<int>) { return p(1); }
int dfl_fref(FR r = h<int>) { return r(1); }
int dfl_fref_ded(FR r = h) { return r(1); }
int dfl_braced(FP p = {&h<int>}) { return p(1); }

struct Mem {
  int m_exp(FP p = &h<int>) { return p(1); }
  int m_ded(FP p = &h) { return p(1); }
  int m_cref(const FP &p = &h<int>) { return p(1); }
};

struct Nsdmi {
  FP p1 = &h<int>;
  FP p2 = &h;
  FR r = h<int>;
};

template <class X> int tdfl(FP p = &h<X>) { return p(1); }

FP after = &h<int>;

int run_all() {
  Mem mem;
  Nsdmi nsdmi;
  return dfl_exp() + dfl_exp() + dfl_ded() + dfl_cref() + dfl_cref_ded()
       + dfl_rref() + dfl_fref() + dfl_fref_ded() + dfl_braced()
       + mem.m_exp() + mem.m_ded() + mem.m_cref()
       + nsdmi.p1(1) + nsdmi.p2(1) + nsdmi.r(1)
       + tdfl<int>() + after(1);
}
} // namespace DefaultArgs

int use() {
  M m;
  return sib_before() + sib_after() + gp_exp(1) + gp_ded(1) + gp_dbl(1.0)
       + gp_auto(1) + ga_exp(1) + gda_exp(1) + gtwo_i(1) + gtwo_d(1.0)
       + gnttp_i(1) + galias_i(1) + SibClass<int>::f() + b_direct(1, 2L)
       + Retarget::hp_retarget(1, 2L) + Retarget::hp_same(1, 2L)
       + m_sm1(1) + m_sm2(1.0) + (m.*m_nsm1)(1) + (m.*m_nsm2)(1.0)
       + m.from_inside()(1) + tm_sm1(1) + tm_sm2(1.0) + Pref::p2(1.0)
       + g_plain<int>(1) + g_plain(1) + B::h<int, long>(1, 2L) + Ctx::run_all()
       + DefaultArgs::run_all();
}
