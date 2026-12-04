// [temp.arg.nontype], [expr.const]: mutually recursive, self-referential,
// and forward-declared `extern const` variables defined `constexpr` as
// class-type and pointer non-type template arguments (WP-4294).
//@ expect: run
//@ std: c++20
//@ oracle: gcc
//@ stdout: 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18
#include <cstdio>

struct N {
  const N *p;
};
template <N x> struct A {};
template <const N *p> struct P {};

// 2-cycle of forward-declared `extern const` defined `constexpr`.
extern const N m1, m2;
constexpr N m1{&m2};
constexpr N m2{&m1};
static_assert(m1.p == &m2 && m2.p == &m1);
static_assert(m1.p->p == &m1 && m2.p->p == &m2);
static_assert(__is_same(P<&m2>, P<m1.p>));
static_assert(__is_same(P<&m1>, P<m2.p>));
static_assert(__is_same(P<&m1>, P<m1.p->p>));

// Self-referential.
extern const N s;
constexpr N s{&s};
static_assert(s.p == &s && s.p->p == &s);
static_assert(__is_same(P<&s>, P<s.p>));

// 3-cycle.
extern const N c1, c2, c3;
constexpr N c1{&c2};
constexpr N c2{&c3};
constexpr N c3{&c1};
static_assert(c1.p == &c2 && c2.p == &c3 && c3.p == &c1);
static_assert(c1.p->p->p == &c1);

// Static data member cycle.
struct S {
  static const N sm1, sm2;
};
constexpr N S::sm1{&S::sm2};
constexpr N S::sm2{&S::sm1};
static_assert(S::sm1.p == &S::sm2 && S::sm2.p == &S::sm1);
static_assert(S::sm1.p->p == &S::sm1);

// Internal-linkage (anonymous namespace) cycle.
namespace {
extern const N am1, am2;
constexpr N am1{&am2};
constexpr N am2{&am1};
} // namespace
static_assert(am1.p == &am2 && am2.p == &am1);

// Array of pointers cycle and mutually pointing array elements.
struct Arr {
  const Arr *p[2];
};
template <Arr x> struct AA {};
extern const Arr arr1, arr2;
constexpr Arr arr1{{&arr2, &arr1}};
constexpr Arr arr2{{&arr1, &arr2}};
static_assert(arr1.p[0] == &arr2 && arr1.p[1] == &arr1);
static_assert(arr1.p[0]->p[0] == &arr1);

extern const N narr[2];
constexpr N narr[2] = {{&narr[1]}, {&narr[0]}};
static_assert(narr[0].p == &narr[1] && narr[1].p == &narr[0]);
static_assert(narr[0].p->p == &narr[0]);

// Reference member cycle.
struct R {
  int tag;
  const R &r;
};
template <R x> struct AR {};
extern const R r1, r2;
constexpr R r1{1, r2};
constexpr R r2{2, r1};
static_assert(&r1.r == &r2 && &r2.r == &r1);
static_assert(&r1.r.r == &r1);

int tag(A<m1>) { return 1; }
int tag(A<m2>) { return 2; }
int tag(A<s>) { return 3; }
int tag(A<c1>) { return 4; }
int tag(A<c2>) { return 5; }
int tag(A<c3>) { return 6; }
int tag(A<S::sm1>) { return 7; }
int tag(A<S::sm2>) { return 8; }
int tag(A<am1>) { return 9; }
int tag(A<am2>) { return 10; }
int tag(AA<arr1>) { return 11; }
int tag(AA<arr2>) { return 12; }
int tag(A<narr[0]>) { return 13; }
int tag(A<narr[1]>) { return 14; }
int tag(AR<r1>) { return 15; }
int tag(AR<r2>) { return 16; }
int ptag(P<&m1>) { return 17; }
int ptag(P<m1.p>) { return 18; }

int main() {
  if (m1.p != &m2 || m2.p != &m1 || m1.p->p != &m1 || s.p != &s)
    return 1;
  if (c1.p->p->p != &c1 || S::sm1.p != &S::sm2 || &r1.r != &r2)
    return 2;
  std::printf(
      "%d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d\n",
      tag(A<m1>{}), tag(A<m2>{}), tag(A<s>{}),
      tag(A<c1>{}), tag(A<c2>{}), tag(A<c3>{}),
      tag(A<S::sm1>{}), tag(A<S::sm2>{}),
      tag(A<am1>{}), tag(A<am2>{}),
      tag(AA<arr1>{}), tag(AA<arr2>{}),
      tag(A<narr[0]>{}), tag(A<narr[1]>{}),
      tag(AR<r1>{}), tag(AR<r2>{}),
      ptag(P<m2.p>{}), ptag(P<&m2>{}));
}
