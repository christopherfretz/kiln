// [expr.const], [temp.arg.nontype]: thawing a global, template parameter
// object, or lifetime-extended temporary that points to an ephemeral target
// (an object currently under construction, a resolving placeholder, or a
// forward-declared `extern const` variable not yet defined) must not bake a
// dangling stack pointer or stale provisional slot into static evaluator cache
// (WP-4294).
//@ expect: compile-ok
//@ std: c++20
//@ oracle: gcc

struct N {
  const N *p;
};
template <N x> struct A {
  static constexpr const N *get() { return x.p; }
};

// 1. Pre-evaluated global + memoized getter + TPO before `m2` is defined.
extern const N m2;
constexpr N m1{&m2};
constexpr const N *get_m1p() { return m1.p; }
static_assert(m1.p == &m2);
static_assert(get_m1p() == &m2);
static_assert(A<m1>::get() == &m2);
constexpr N m2{&m1};
static_assert(m1.p == &m2 && m2.p == &m1);
static_assert(m1.p->p == &m1 && m2.p->p == &m2);
static_assert(get_m1p() == &m2 && get_m1p()->p == &m1);
static_assert(A<m1>::get() == &m2 && A<m1>::get()->p == &m1);

// 2. Reading an already-initialized member of `k2` through `k1.p` during
// `k2`'s own initializer, both without and with prior resolution of `k1`.
struct M {
  int x;
  const M *p;
  int y;
};
extern const M k1, k2;
constexpr M k1{1, &k2, 2};
constexpr M k2{10, &k1, k1.p->x + (k1.p == &k2 ? 30 : 0)};
static_assert(k2.y == 40);
static_assert(k1.p == &k2 && k1.p->y == 40);

extern const M q1, q2;
constexpr M q1{1, &q2, 2};
static_assert(q1.x == 1);
constexpr M q2{10, &q1, q1.p->x + (q1.p == &q2 ? 30 : 0)};
static_assert(q2.y == 40);
static_assert(q1.p == &q2 && q1.p->y == 40);

// 3. Cycle with an extra provisional field defined later.
struct M2 {
  const M2 *p1;
  const M2 *p2;
};
extern const M2 ma, mb, mc;
constexpr M2 ma{&mb, &mc};
constexpr M2 mb{&ma, nullptr};
static_assert(ma.p1 == &mb && mb.p1 == &ma && ma.p2 == &mc);
constexpr M2 mc{&ma, &mb};
static_assert(ma.p1 == &mb && mb.p1 == &ma && ma.p2 == &mc);
static_assert(ma.p2->p1 == &ma && ma.p2->p2 == &mb);
static_assert(mb.p1->p2->p1 == &ma);

// 4. Scalar mutually recursive `extern const` / `constexpr` pointers.
extern const void *const vp1;
extern const void *const vp2;
constexpr const void *const vp1 = &vp2;
constexpr const void *const vp2 = &vp1;
static_assert(vp1 == &vp2 && vp2 == &vp1);
