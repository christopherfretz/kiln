// A function template-id used as a non-type template argument (explicit with or
// without `&`, reference NTTP, pointer-to-member NTTP, pack of NTTPs, default
// template argument on namespace/class/member/variable/alias templates, and
// dependent defaults instantiated later with differing target types) follows
// `[over.over]` retargeting for its written-reference entry, `found`, `udir`,
// lookup routes, `SpecRef`, and `SubstRef` keys ([temp.arg.nontype]/2,
// [over.over]/1, [temp.param]/13, spec/ast.md §18.11.1, §18.16, WP-5027).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: nttp-template-id-retarget.refs

template <typename T> void m(T) {}
template <typename T, typename U> void m(T, U) {}
template <void (*P)(int, double)> void k() { P(1, 2.0); }
template <void (*P)(int, double) = m<int>> void kd() { P(1, 2.0); }
template <void (*P)(int, double)> struct C {};
template <void (*P)(int, double) = m<int>> struct CD {};
template <void (&R)(int, double)> void kr() { R(1, 2.0); }
template <void (*...Ps)(int, double)> void kp() {}
template <void (*...Ps)(int, double)> struct CP {};
template <void (*P)(int, double) = m<int>> constexpr auto vd = P;
template <void (*P)(int, double) = m<int>> using Ad = C<P>;

struct S {
  template <typename T> static void sm(T) {}
  template <typename T, typename U> static void sm(T, U) {}
  template <void (*P)(int, double) = sm<int>> static void k() { P(1, 2.0); }
};

struct M {
  template <typename T> void mf(T) {}
  template <typename T, typename U> void mf(T, U) {}
};
template <void (M::*P)(int, double)> void km(M &o) { (o.*P)(1, 2.0); }
template <void (M::*P)(int, double) = &M::mf<int>> void kmd(M &o) { (o.*P)(1, 2.0); }

template <typename X> struct ST {
  template <typename T> static void sm(T) {}
  template <typename T, typename U> static void sm(T, U) {}
  template <void (*P)(int, double) = sm<int>> static void k() { P(1, 2.0); }
  template <typename A, void (*P)(int, A) = sm<int>> static void kd_dep() { P(1, A{}); }
};

template <typename Sig, Sig P = m<int>> struct Vary {};
template <typename Sig> concept HasVary = requires { typename Vary<Sig>; };
static_assert(HasVary<void (*)(int)>);
static_assert(HasVary<void (*)(int, double)>);
static_assert(!HasVary<int>);

template <typename A, void (*P)(int, A) = m<int>> void kd_dep() { P(1, A{}); }
template <typename A, void (*P)(A, double) = m<A>> struct CD_dep_expr {};

template <typename Sig, Sig P> void call_nttp() { P(1, 2.0); }
template <typename Sig> void pass_nttp() { call_nttp<Sig, m<int>>(); }

namespace ua { template <typename T> void um(T) {} }
namespace ub { template <typename T, typename U> void um(T, U) {} }
using namespace ua;
using namespace ub;
template <void (*P)(int, double)> void ku() { P(1, 2.0); }
template <void (*P)(int, double) = um<int>> void kud() { P(1, 2.0); }
template <typename Sig, Sig P = um<int>> struct VaryU {};

// Speculative overload control: losing overload `ovk(long)` retargets `m<int>`
// to `m<int, double>`, while winning overload `ovk(int)` keeps `m<int>`.
template <void (*P)(int, double)> void ovk(long) {}
template <void (*P)(int)> void ovk(int) {}

void use() {
  k<m<int>>();
  k<&m<int>>();
  kd<>();
  C<m<int>> c1;
  C<&m<int>> c2;
  CD<> cd;
  kr<m<int>>();
  kp<m<int>, &m<int>>();
  CP<m<int>, &m<int>> cp;
  auto p1 = vd<>;
  Ad<> a1;
  S::k<>();
  M o;
  km<&M::mf<int>>(o);
  kmd<>(o);
  ST<int>::k<>();
  ST<int>::kd_dep<double>();
  Vary<void (*)(int)> v1;
  Vary<void (*)(int, double)> v2;
  kd_dep<double>();
  CD_dep_expr<int> cd_dep;
  pass_nttp<void (*)(int, double)>();
  ku<um<int>>();
  ku<&um<int>>();
  kud<>();
  VaryU<void (*)(int)> vu1;
  VaryU<void (*)(int, double)> vu2;
  ovk<m<int>>(0);
  (void)c1; (void)c2; (void)cd; (void)cp; (void)p1; (void)a1;
  (void)v1; (void)v2; (void)cd_dep; (void)vu1; (void)vu2;
}

// Non-dependent function template-id defaults on member variable, alias,
// class, and function templates of a class template (direct use and reached
// through another class template).
template <typename T> struct MemberTmpl {
  template <void (*P)(int, double) = m<int>> static constexpr auto v = P;
  template <void (*P)(int, double) = m<int>> using A = C<P>;
  template <void (*P)(int, double) = m<int>> struct In {};
  template <void (*P)(int, double) = m<int>> static void f() { P(1, 2.0); }
};
template <typename T> struct MemberTmplKeep {
  template <void (*P)(int) = m<int>> struct In {};
};
template <typename T> struct CrossOuter {
  template <void (*P)(int, double) = m<int>> struct In {};
};
template <typename T> struct CrossReach {
  using X = typename CrossOuter<T>::template In<>;
};
template <typename T> struct MemberDep {
  template <typename A> static void sm(A) {}
  template <typename A, typename B> static void sm(A, B) {}
  template <void (*P)(int, double) = sm<int>> static constexpr auto v = P;
  template <void (*P)(int, double) = sm<int>> using A = C<P>;
  template <void (*P)(int, double) = sm<int>> struct In {};
};
template <typename T> struct CrossDepReach {
  using X = typename MemberDep<T>::template In<>;
  static constexpr auto xv = MemberDep<T>::template v<>;
  using XA = typename MemberDep<T>::template A<>;
};

// Controls: a single-template template-id default stays non-dependent with
// complete routes and no key; a plain overloaded function name default creates
// no DefaultTemplateArg key.
template <typename T> void single_f(T) {}
void plain_h(int) {}
void plain_h(double) {}
template <typename Sig, Sig P = single_f<int>> struct SingleTidDefault {};
template <typename Sig, Sig P = plain_h> struct PlainOverloadDefault {};

void use_member_and_controls() {
  auto mv = MemberTmpl<int>::v<>;
  MemberTmpl<int>::A<> ma;
  MemberTmpl<int>::template In<> mi;
  MemberTmpl<int>::f<>();
  MemberTmplKeep<int>::template In<> mk;
  CrossReach<char>::X cx;
  CrossDepReach<char>::X cdx;
  auto cdv = CrossDepReach<char>::xv;
  CrossDepReach<char>::XA cda;
  SingleTidDefault<void (*)(int)> sw;
  PlainOverloadDefault<void (*)(int)> pw1;
  PlainOverloadDefault<void (*)(double)> pw2;
  (void)mv; (void)ma; (void)mi; (void)mk; (void)cx;
  (void)cdx; (void)cdv; (void)cda; (void)sw; (void)pw1; (void)pw2;
}
