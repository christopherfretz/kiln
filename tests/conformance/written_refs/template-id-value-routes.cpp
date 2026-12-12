// Explicit-argument function template-ids used as values carry complete
// lookup routes through early single-specialization resolution and
// `[over.over]` retargeting, both at parse time and during template
// instantiation ([over.over]/1, [over.over]/3, [temp.arg.explicit]/4,
// [basic.lookup.unqual], [class.member.lookup]/2, WP-4964).
//@ std: c++20
//@ written-refs: template-id-value-routes.refs

template <typename T> void f(T) {}
void (*decay_p)(int) = f<int>;
void (*addr_p)(int) = &f<int>;
void (&ref_bind)(int) = f<int>;
template <void (*Fn)(int)> struct Holder {};
Holder<f<int>> nttp_decay;
Holder<&f<int>> nttp_addr;
void (*paren_p1)(int) = (f<int>);
void (*paren_p2)(int) = (&f<int>);
void (*paren_p3)(int) = &(f<int>);
auto auto_decay = f<int>;
auto auto_addr = &f<int>;

namespace ns {
template <typename T> void nf(T) {}
} // namespace ns
namespace ns_via {
using namespace ns;
}
namespace ns2 {
template <typename T> void nf2(T) {}
}
namespace ns3_leaf {
template <typename T> void nf3(T) {}
}
namespace ns3_mid {
using namespace ns3_leaf;
}
namespace ns_inl {
inline namespace v1 {
template <typename T> void inf(T) {}
} // namespace v1
} // namespace ns_inl

void (*qual_decay)(int) = ns::nf<int>;
void (*qual_addr)(int) = &ns::nf<int>;
void (*qual_global)(int) = ::f<int>;
void (*qual_udir)(int) = &ns_via::nf<int>;
void (*qual_inl)(int) = &ns_inl::inf<int>;

namespace unqual_routes {
using ns::nf;
using namespace ns2;
using namespace ns3_mid;
void (*u_shadow)(int) = &nf<int>;
void (*u_dir)(int) = nf2<int>;
void (*u_chain)(int) = &nf3<int>;
void block_scope() {
  using ns::nf;
  void (*b_shadow)(int) = &nf<int>;
}
} // namespace unqual_routes

// Overloaded template names with explicit arguments: matching early candidate
// and `[over.over]` retargeting across decay, address-of, reference binding,
// static_cast, and NTTP.
template <typename T> void ov1(T) {}
template <typename T, typename U> void ov1(T, U) {}
void (*ov_early)(int) = ov1<int>;
void (*ov_retarget_decay)(int, double) = ov1<int>;
void (*ov_retarget_addr)(int, double) = &ov1<int>;
void (&ov_retarget_ref)(int, double) = ov1<int>;
auto ov_retarget_cast = static_cast<void (*)(int, double)>(ov1<int>);
template <void (*Fn)(int, double)> struct Holder2 {};
Holder2<ov1<int>> ov_retarget_nttp;

// Overloaded template names across distinct using-declarations and
// using-directives (both unqualified and qualified).
namespace ov_a {
template <typename T> void ovm(T) {}
}
namespace ov_b {
template <typename T, typename U> void ovm(T, U) {}
}
namespace ov_using {
using ov_a::ovm;
using ov_b::ovm;
void (*u_retarget)(int, double) = ovm<int>;
void (*u_early)(int) = ovm<int>;
} // namespace ov_using
namespace ov_udir {
using namespace ov_a;
using namespace ov_b;
void (*d_retarget)(int, double) = ovm<int>;
void (*d_early)(int) = ovm<int>;
} // namespace ov_udir
namespace ov_qual {
using namespace ov_a;
using namespace ov_b;
}
void (*q_retarget)(int, double) = ov_qual::ovm<int>;

// Single template with defaulted second parameter retargeted to a non-default
// specialization of the same template.
template <typename T, typename U = int> void fd(T, U) {}
void (*fd_retarget)(int, double) = fd<int>;

// Deferred template-ids: both overloads require target deduction, or
// placeholder `auto` return type delays resolution until use.
template <typename T, typename U> void ov2(T, U) {}
template <typename T, typename U> void ov2(T, U *) {}
void (*ov2_deduced)(int, double *) = ov2<int>;

template <typename T> auto ov_auto(T x) { return x; }
auto auto_cold = &ov_auto<double>;
int (*auto_target)(int) = ov_auto<int>;
auto auto_warm = &ov_auto<int>;

// Operator template-id used as a value.
struct OpTag {};
template <typename T> int operator+(OpTag, T) { return 0; }
int (*op_val)(OpTag, int) = &operator+<int>;

// Passing an explicit-args template-id to a template function (deduced callee).
namespace algo {
template <typename T> void cleanup(T *x) { delete x; }
template <typename C, typename F> void for_each(const C &, F) {}
struct Item {};
void run_unqual() {
  int c = 0;
  for_each(c, cleanup<Item>);
  for_each(c, &cleanup<Item>);
}
} // namespace algo
void run_qual() {
  int c = 0;
  algo::for_each(c, algo::cleanup<algo::Item>);
}

// Member templates: static, non-static, object access, type-valued specifier,
// unqualified in-class (final vs exposed to a dependent base).
struct S {
  template <typename T> static void sf(T) {}
  template <typename T> void mf(T) {}
  void in_class() {
    void (*mi1)(int) = sf<int>;
    void (*mi2)(int) = &sf<int>;
  }
};
void (*mem_static_decay)(int) = S::sf<int>;
void (*mem_static_addr)(int) = &S::sf<int>;
void (S::*mem_pmf)(int) = &S::mf<int>;
S s_obj;
void (*mem_obj_decay)(int) = s_obj.sf<int>;
void (*mem_obj_addr)(int) = &s_obj.sf<int>;
void (*mem_spec_static)(int) = decltype(s_obj)::sf<int>;
void (S::*mem_spec_pmf)(int) = &decltype(s_obj)::mf<int>;

struct BaseMem {
  template <typename T> static void bsf(T) {}
};
struct EmptyBase {};
template <typename B> struct DepBaseMixed : BaseMem, B {
  void test() {
    // Fail-closed: `bsf` comes from non-dependent `BaseMem` alongside
    // dependent base `B`, so member lookup is not final.
    void (*p)(int) = bsf<int>;
  }
};

// Inside templates: non-dependent args (single and overloaded, matching and
// retargeted, plus fail-closed dependent target) and dependent args.
template <typename T> void tmpl_nondep() {
  void (*p)(int) = f<int>;
  void (*q1)(int) = ov1<int>;
  void (*q2)(int) = &ov1<int>;
  void (&q3)(int) = ov1<int>;
  Holder<ov1<int>> q4;
  auto q5 = ov1<int>;
  auto q6 = &ov1<int>;
  auto q7 = static_cast<void (*)(int)>(ov1<int>);
  void (*r)(int, double) = ov1<int>;
  void (*d)(int, double) = fd<int>;
}

template <typename F> void tmpl_dep_target() {
  // Fail-closed: overloaded template-id inside a template body whose target
  // type `F` is dependent and may retarget across instantiations.
  F p = ov1<int>;
}

template <typename T> void tmpl_dep() {
  void (*p)(T) = f<T>;
  void (*q)(T) = &f<T>;
  void (&r)(T) = f<T>;
  Holder<f<T>> h;
  void (*ovp)(T, double) = ov1<T>;
  void (*ovq)(T, double) = &ov1<T>;
  void (*qp)(T) = ns::nf<T>;
  void (*qq)(T) = &ns::nf<T>;
  void (*fdp)(T, double) = fd<T>;
  void (*qr)(T, double) = ov_qual::ovm<T>;
}

namespace ov_udir {
template <typename T> void tmpl_dep_ovm() {
  void (*p)(T, double) = ovm<T>;
}
} // namespace ov_udir

struct M {
  template <typename T> static void ms(T) {}
  template <typename T, typename U> static void ms(T, U) {}
  template <typename T> void mm(T) {}
  template <typename T, typename U> void mm(T, U) {}
};
template <typename C, typename T> void tmpl_dep_mem(C &c) {
  void (*p)(T) = C::template ms<T>;
  void (C::*m)(T, double) = &C::template mm<T>;
  void (*o)(T) = c.template ms<T>;
}

template <typename T>
concept HasRetarget = requires { static_cast<void (*)(T, double)>(&ov1<T>); };
static_assert(HasRetarget<int>);

void instantiate_all() {
  tmpl_nondep<int>();
  tmpl_dep_target<void (*)(int)>();
  tmpl_dep_target<void (*)(int, double)>();
  tmpl_dep<int>();
  ov_udir::tmpl_dep_ovm<int>();
  M m_obj;
  tmpl_dep_mem<M, int>(m_obj);
  DepBaseMixed<EmptyBase> dm;
  dm.test();
}

// Unqualified overloaded member function templates retargeted by [over.over]
// in a non-template class (complete empty routes) and in a class template
// inheriting from a non-dependent base alongside a dependent base
// (fail-closed incomplete routes, WP-4970).
struct MemberRetarget {
  template <typename T> static void m(T) {}
  template <typename T, typename U> static void m(T, U) {}
  void g() {
    void (*b)(int, double) = m<int>;
    void (*c)(int, double) = &m<int>;
  }
};
struct Base2 {
  template <typename U> static void bm(U) {}
  template <typename U, typename V> static void bm(U, V) {}
};
template <typename B> struct DM : Base2, B {
  void g() {
    void (*p)(int, double) = bm<int>;
  }
};
void instantiate_member_retarget() {
  DM<EmptyBase> dm2;
  dm2.g();
}
