// [temp.type]/2.4, [class.union]: a pointer template argument that
// designates a subobject 40 unions deep, where every union repeats one
// member type (`union U_i { char pad[1]; N_{i-1} a, b; }`), so each
// level selects one of two members at one offset. Laying out such a type
// and designating the subobject is linear in the depth: kiln listed the
// unions of a type once per member path, 2^depth entries (depth 25 took
// 1.9 s, depth 27 more than 6 GiB), and now once per (offset, union
// type) (spec/oven.md "Union member designators", WP-3869). The two
// arguments differ by the member they designate. Reduced from
// downstream code; the generator is `D = 40`, `N_0 : E { int x, y; }`,
// `N_i : E { int h; U_i u; }`, `g.u.b` repeated D times.
//@ expect: compile-ok
//@ std: c++26
//@ mem<=256
struct E {};
struct N0 : E { int x; int y; };
union U1 { char pad[1]; N0 a; N0 b; };
struct N1 : E { int h; U1 u; };
union U2 { char pad[1]; N1 a; N1 b; };
struct N2 : E { int h; U2 u; };
union U3 { char pad[1]; N2 a; N2 b; };
struct N3 : E { int h; U3 u; };
union U4 { char pad[1]; N3 a; N3 b; };
struct N4 : E { int h; U4 u; };
union U5 { char pad[1]; N4 a; N4 b; };
struct N5 : E { int h; U5 u; };
union U6 { char pad[1]; N5 a; N5 b; };
struct N6 : E { int h; U6 u; };
union U7 { char pad[1]; N6 a; N6 b; };
struct N7 : E { int h; U7 u; };
union U8 { char pad[1]; N7 a; N7 b; };
struct N8 : E { int h; U8 u; };
union U9 { char pad[1]; N8 a; N8 b; };
struct N9 : E { int h; U9 u; };
union U10 { char pad[1]; N9 a; N9 b; };
struct N10 : E { int h; U10 u; };
union U11 { char pad[1]; N10 a; N10 b; };
struct N11 : E { int h; U11 u; };
union U12 { char pad[1]; N11 a; N11 b; };
struct N12 : E { int h; U12 u; };
union U13 { char pad[1]; N12 a; N12 b; };
struct N13 : E { int h; U13 u; };
union U14 { char pad[1]; N13 a; N13 b; };
struct N14 : E { int h; U14 u; };
union U15 { char pad[1]; N14 a; N14 b; };
struct N15 : E { int h; U15 u; };
union U16 { char pad[1]; N15 a; N15 b; };
struct N16 : E { int h; U16 u; };
union U17 { char pad[1]; N16 a; N16 b; };
struct N17 : E { int h; U17 u; };
union U18 { char pad[1]; N17 a; N17 b; };
struct N18 : E { int h; U18 u; };
union U19 { char pad[1]; N18 a; N18 b; };
struct N19 : E { int h; U19 u; };
union U20 { char pad[1]; N19 a; N19 b; };
struct N20 : E { int h; U20 u; };
union U21 { char pad[1]; N20 a; N20 b; };
struct N21 : E { int h; U21 u; };
union U22 { char pad[1]; N21 a; N21 b; };
struct N22 : E { int h; U22 u; };
union U23 { char pad[1]; N22 a; N22 b; };
struct N23 : E { int h; U23 u; };
union U24 { char pad[1]; N23 a; N23 b; };
struct N24 : E { int h; U24 u; };
union U25 { char pad[1]; N24 a; N24 b; };
struct N25 : E { int h; U25 u; };
union U26 { char pad[1]; N25 a; N25 b; };
struct N26 : E { int h; U26 u; };
union U27 { char pad[1]; N26 a; N26 b; };
struct N27 : E { int h; U27 u; };
union U28 { char pad[1]; N27 a; N27 b; };
struct N28 : E { int h; U28 u; };
union U29 { char pad[1]; N28 a; N28 b; };
struct N29 : E { int h; U29 u; };
union U30 { char pad[1]; N29 a; N29 b; };
struct N30 : E { int h; U30 u; };
union U31 { char pad[1]; N30 a; N30 b; };
struct N31 : E { int h; U31 u; };
union U32 { char pad[1]; N31 a; N31 b; };
struct N32 : E { int h; U32 u; };
union U33 { char pad[1]; N32 a; N32 b; };
struct N33 : E { int h; U33 u; };
union U34 { char pad[1]; N33 a; N33 b; };
struct N34 : E { int h; U34 u; };
union U35 { char pad[1]; N34 a; N34 b; };
struct N35 : E { int h; U35 u; };
union U36 { char pad[1]; N35 a; N35 b; };
struct N36 : E { int h; U36 u; };
union U37 { char pad[1]; N36 a; N36 b; };
struct N37 : E { int h; U37 u; };
union U38 { char pad[1]; N37 a; N37 b; };
struct N38 : E { int h; U38 u; };
union U39 { char pad[1]; N38 a; N38 b; };
struct N39 : E { int h; U39 u; };
union U40 { char pad[1]; N39 a; N39 b; };
struct N40 : E { int h; U40 u; };
N40 g;
template <auto P, int K> int ei() { return 0; }
template <auto P> struct A {};
template int ei<static_cast<const void *>(&g.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.x), 0>();
template int ei<static_cast<const void *>(&g.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.y), 1>();
static_assert(!__is_same(A<&g.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.x>, A<&g.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.a.x>));
static_assert(__is_same(A<&g.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.y>, A<&g.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.x + 1>) == false);
static_assert(&g.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.y == &g.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.u.b.x + 1);
