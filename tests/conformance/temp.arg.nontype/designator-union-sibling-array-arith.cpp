//@ expect: compile-ok
//@ std: c++26
// [expr.add]/4: pointer arithmetic within one member of a union whose
// other member is an array of the same element type at the same bytes:
// the pointer steps within the member it designates, not the sibling
// array (WP-3869; reduced from the generated shapes of the designator L1
// property test).
template <auto P> struct Tag {};

union U { int a[1]; int b[1][2]; };
struct G { int pad; U u; } g;
constexpr int *p = &g.u.b[0][0];
static_assert(__is_same(Tag<p + 1>, Tag<&g.u.b[0][1]>));

constexpr int f() {
  G x{};
  x.u.b[0][0] = 1;
  x.u.b[0][1] = 7;
  int *q = &x.u.b[0][0];
  return *(q + 1);
}
static_assert(f() == 7);

// One past the end of `b[0]` is not `b[1][0]` ([temp.type]/2), though
// the sibling `a` has an element at those bytes.
union V { int a[2]; int b[2][1]; };
struct H { V v; int z; } h;
static_assert(!__is_same(Tag<&h.v.b[0][0] + 1>, Tag<&h.v.b[1][0]>));

// One past the end of a member of a union nested in a struct, a sibling
// array of the outer union over the same bytes: one past `q.b`, not
// `r.b` (whose address `arr[1]` has).
union Q1 { int a; int b; };
struct Q2 { Q1 q; Q1 r; };
union Q3 { Q2 m; int arr[2]; };
struct Q4 { Q3 u; } q4;
static_assert(!__is_same(Tag<&q4.u.m.q.b + 1>, Tag<&q4.u.m.r.b>));
static_assert(__is_same(Tag<&q4.u.arr[0] + 1>, Tag<&q4.u.arr[1]>));

// A struct member of an array in a union is not an array element: one
// past `s[0].y` is not `s[1].x`, though the sibling `i` has an element
// at those bytes.
struct P2 { int x, y; };
union US { P2 s[2]; int i[4]; };
struct HS { US u; } hs;
static_assert(!__is_same(Tag<&hs.u.s[0].y + 1>, Tag<&hs.u.s[1].x>));
static_assert(__is_same(Tag<&hs.u.i[1] + 1>, Tag<&hs.u.i[2]>));
constexpr long sub_i() {
  US u{.i{}};
  return &u.i[3] - &u.i[1];
}
static_assert(sub_i() == 2);
constexpr long sub_past() {
  US u{};
  int *q = &u.s[0].y;
  return (q + 1) - q;
}
static_assert(sub_past() == 1);
