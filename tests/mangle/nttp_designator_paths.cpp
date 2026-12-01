// [temp.type]/2.4, [basic.compound]/3, Itanium C++ ABI 5.1.5.4 (`so
// <type> <expr> [<offset>] <union-selector>* [p] E`): a pointer template
// argument is mangled from its designator: the object it designates,
// the union members on the way (one selector per union, the first
// member's `_` included), and `p` for one past the end of that object
// (WP-3869). Pointers at one address that designate different objects
// get different symbols, as clang mangles them.
template <auto P> int ei() { return 0; }
template <auto P, int K> int ek() { return 0; }

// One past the end of a union member against the next member (K1).
struct T { union { int a; int b; } u; int c; } t;
template int ei<&t.u.a + 1>();
template int ei<&t.u.b + 1>();
template int ei<&t.c>();
// One past the end of a union's array members, at the end of the
// complete object.
union UA { int a[2]; int b[2]; } ua;
template int ei<ua.a + 2>();
template int ei<ua.b + 2>();

// One past the end of a member against the next member (K2).
struct P2 { int a; int b; } s;
template int ei<&s.a + 1>();
template int ei<&s.b>();

// Arrays of arrays: the end of a row against the next row.
int m[2][2];
template int ei<m[0] + 2>();
template int ei<&m[1][0]>();
template int ei<m[1] + 2>();

// The end of a base against the first derived member.
struct B { int x; };
struct D : B { int y; } d;
template int ei<static_cast<B *>(&d) + 1>();
template int ei<&d.x + 1>();
template int ei<&d.y>();

// A virtual base subobject (K3): no `p`.
struct VB { int v; };
struct M1 : virtual VB { int m1; };
struct M2 : virtual VB { int m2; };
struct VD : M1, M2 { int z; } vd;
struct BoxV { const void *p; };
template <BoxV V> int eb() { return 0; }
template int ei<static_cast<const void *>(static_cast<VB *>(&vd))>();
template int ei<static_cast<const void *>(&vd.v)>();
template int ei<static_cast<VB *>(&vd)>();
template int ei<&vd.v>();
template int ei<&vd.m2>();
template int ei<static_cast<M2 *>(&vd)>();
template int eb<BoxV{static_cast<VB *>(&vd)}>();
template int eb<BoxV{&vd.v}>();

// Empty bases and `[[no_unique_address]]` members at one offset: told
// apart by the designated type.
struct E1 {};
struct E2 {};
struct EB : E1, E2 { int k; } eb2;
template int ei<static_cast<E1 *>(&eb2)>();
template int ei<static_cast<E2 *>(&eb2)>();
template int ei<&eb2.k>();
template int ei<static_cast<const void *>(static_cast<E2 *>(&eb2))>();
struct NU { [[no_unique_address]] E1 e; int k; } nu;
template int ei<&nu.e>();
template int ei<&nu.k>();
template int ei<&nu.e + 1>();

// A non-virtual diamond: the two `A` subobjects.
struct A0 { int q; };
struct L0 : A0 { int l; };
struct R0 : A0 { int r; };
struct DD : L0, R0 { int w; } dd;
template int ei<static_cast<A0 *>(static_cast<L0 *>(&dd))>();
template int ei<static_cast<A0 *>(static_cast<R0 *>(&dd))>();
template int ei<static_cast<A0 *>(static_cast<L0 *>(&dd)) + 1>();
template int ei<&dd.l>();

// Nested unions with one member type: each level selects its member.
struct N0 { int x; int y; };
union U1 { char pad[1]; N0 a; N0 b; };
struct N1 { int h; U1 u; };
union U2 { char pad[1]; N1 a; N1 b; };
struct N2 { int h; U2 u; } g2;
template int ek<static_cast<const void *>(&g2.u.b.u.b.x), 0>();
template int ek<static_cast<const void *>(&g2.u.a.u.b.x), 0>();
template int ek<static_cast<const void *>(&g2.u.b.u.a.x), 0>();
template int ek<&g2.u.b.u.b.y, 1>();
template int ek<&g2.u.b.u.b.y + 1, 1>();
// One past the end of a member of a union nested in a struct, where a
// sibling array of the outer union covers the same bytes: the pointer
// steps within the member it designates, so `&q4.u.m.q.b + 1` is one
// past `q.b`, not `arr[1]` (`r.b`'s address).
union Q1 { int a; int b; };
struct Q2 { Q1 q; Q1 r; };
union Q3 { Q2 m; int arr[2]; };
struct Q4 { Q3 u; } q4;
template int ei<&q4.u.m.q.b + 1>();
template int ei<&q4.u.m.r.b>();
template int ei<&q4.u.arr[0] + 1>();
// A pointer to a member of a non-primary base converted to the derived
// class: `mc` carries the conversion's `this` adjustment.
struct MB { int x; int y; };
struct MB2 { int q; };
struct MD : MB, MB2 { int z; };
template <auto M> int em() { return 0; }
template int em<static_cast<int MD::*>(&MB2::q)>();
template int em<static_cast<int MD::*>(&MB::y)>();
template int em<static_cast<int MB2::*>(static_cast<int MD::*>(&MB2::q))>();
