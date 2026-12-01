//@ expect: compile-ok
//@ std: c++26
//@ xfail(kiln): WP-3869 follow-up, Oven pointer arithmetic in a union takes the extent of the first array member that holds the byte (kiln_oven ty.rs Types::extent_in), not the member the pointer designates, so `&u.b[0][0] + 1` steps within a sibling array
// Pointer arithmetic within one member of a union whose other member is
// an array of the same element type at the same bytes (reduced from the
// generated shapes of the designator L1 property test).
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
