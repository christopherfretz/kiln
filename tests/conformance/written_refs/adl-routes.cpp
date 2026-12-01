// Lookup routes and ADL namespace bringers (spec/ast.md §18.7.4, §18.16,
// WP-3885): every associated namespace records the entities that brought it
// (classes, enumerations, templates of template template arguments); calls,
// operators, literal operators and existing token-less lookups record their
// looked-up names, all routes of the selected non-member function (with
// using-shadows preserved even for specializations), and ROUTES_COMPLETE.
//@ std: c++20
//@ written-refs: adl-routes.refs
#include "Inputs/wp3885-legacy.h"

// R1: ADL through a using-declaration to a function template specialization.
int pick(legacy::F) { return 0; }
int pick(unsigned) { return 1; }
int test_r1() { return pick(legacy::fx | legacy::fy); }

// R2: inline namespace bringers (A brings both v1 and legacy); function in
// legacy gets only AdlNamespace{legacy}; function in v1 gets only
// AdlNamespace{v1} (no second route through legacy, C4).
namespace r2_legacy {
inline namespace v1 {
struct A {};
int fv1(A) { return 1; }
} // namespace v1
int rf(A) { return 2; }
} // namespace r2_legacy
int test_r2() { return rf(r2_legacy::A{}) + fv1(r2_legacy::A{}); }

// R3: template template argument brings its namespace.
namespace r3_m {
template <template <class> class X> struct W {};
} // namespace r3_m
namespace r3_n {
template <class> struct TT {};
template <template <class> class X> int g(r3_m::W<X>) { return 3; }
} // namespace r3_n
int test_r3() { return g(r3_m::W<r3_n::TT>{}); }

// R4: ordinary (via using-directive) + multiple ADL routes (including shadow).
namespace r4_d {
struct T {};
int f(T) { return 4; }
} // namespace r4_d
namespace r4_e {
using r4_d::f;
struct U {};
} // namespace r4_e
using namespace r4_d;
struct R4V : r4_e::U, r4_d::T {};
int test_r4() {
  int r = f(r4_d::T{});
  int s = f(R4V{});
  return r + s;
}

// R5: hidden friend -> AdlFriend{Q}.
namespace r5_n {
struct Q {
  friend int operator|(Q, Q) { return 0; }
};
} // namespace r5_n
int test_r5() { return r5_n::Q{} | r5_n::Q{}; }

// R6: rewritten comparison (`!=` -> `==`) through using-declaration shadow.
bool test_r6() { return legacy::K{1} != legacy::K{2}; }
template <class T> bool neq(T a, T b) { return a != b; }
bool test_r6_dep() { return neq(legacy::K{1}, legacy::K{2}); }

// R7: dependent operator in template specialization carries R1's route.
template <class T> T merge(T a, T b) { return a | b; }
legacy::F test_r7() { return merge(legacy::fx, legacy::fy); }

// R9: built-in candidate on enum operand -> empty routes + ROUTES_COMPLETE.
namespace r9_n {
enum E { a };
} // namespace r9_n
int test_r9() { return r9_n::a | r9_n::a; }

// Control: member operator -> empty routes + ROUTES_COMPLETE.
namespace mem_ctrl {
struct M {
  int operator+(M) const { return 7; }
};
} // namespace mem_ctrl
int test_member_oper() { return mem_ctrl::M{} + mem_ctrl::M{}; }

// Literal operator (UdSuffix) through using-declaration and using-directive.
namespace udl_ns1 {
constexpr int operator""_k(unsigned long long v) { return int(v); }
} // namespace udl_ns1
namespace udl_ns2 {
constexpr int operator""_w(unsigned long long v) { return int(v); }
} // namespace udl_ns2
using udl_ns1::operator""_k;
using namespace udl_ns2;
int test_udl() { return 1_k + 2_w; }

// Existing Implicit (token-less) lookup: range-for with ADL begin/end and
// rewritten `!=` -> `==`.
namespace rng {
namespace detail {
struct Iter {
  int p;
  int operator*() const { return p; }
  Iter &operator++() {
    ++p;
    return *this;
  }
};
bool operator==(Iter a, Iter b) { return a.p == b.p; }
struct Seq {};
Iter begin(Seq) { return {0}; }
Iter end(Seq) { return {2}; }
} // namespace detail
using detail::begin;
using detail::end;
using detail::operator==;
struct Wrap : detail::Seq {};
} // namespace rng
int test_implicit_range_for() {
  int sum = 0;
  for (int x : rng::Wrap{}) {
    sum += x;
  }
  return sum;
}

// Block-scope ordinary routes report the owning function (spec/ast.md §18.16).
namespace blk_w {
int w(int x) { return x; }
} // namespace blk_w
void blk_free() {
  using blk_w::w;
  w(1);
}
struct BlkS {
  void m() {
    using blk_w::w;
    w(1);
  }
};
namespace blk_n {
void g() {
  using blk_w::w;
  w(1);
}
} // namespace blk_n
void blk_local_extern() {
  int w(int);
  w(1);
}
void blk_lambda_and_local_class() {
  using blk_w::w;
  auto lam_own = []() {
    using blk_w::w;
    w(1);
  };
  auto lam_outer = []() { w(1); };
  struct Local {
    void m() {
      using blk_w::w;
      w(1);
    }
  };
  lam_own();
  lam_outer();
  Local{}.m();
}
template <class T> void blk_tmpl(T x) {
  using blk_w::w;
  w(x);
}
void use_blk_tmpl() { blk_tmpl(1); }

// Redeclaration of an extern "C" function in a second namespace keeps the
// visible redeclaration in the associated namespace (C4).
namespace extc_a {
struct T {};
} // namespace extc_a
namespace extc_b {
extern "C" int extc_cf(extc_a::T);
} // namespace extc_b
namespace extc_a {
extern "C" int extc_cf(T);
} // namespace extc_a
int test_extc_redecl() { return extc_cf(extc_a::T{}); }
