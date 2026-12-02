// [temp.type]/2.4, [basic.compound]/3: a pointer template argument prints
// the designator of the object it designates, as clang prints it: one
// past the end of an array as the index past its last element
// (`&ua.b[2]`), one past the end of any other object as `+ 1` (`&s.a +
// 1`, not the next member `&s.b`), a union member past the end with
// its member (`&t.u.b + 1`), a base class subobject as its complete
// object (`&d + 1`, `&vd`) and a member reached through a base with
// that base's name (`&d.B::x`, `&vd.VB::v`; WP-3869).
//@ verify
//@ std: c++26
template <auto p> struct S {};
struct T { union { int a; int b; } u; int c; } t;
union UA { int a[2]; int b[2]; } ua;
struct P2 { int a; int b; } s;
int m[2][2];
int arr[2];
int iv;
struct B { int x; };
struct D : B { int y; } d;
struct VB { int v; };
struct M1 : virtual VB { int m1; };
struct M2 : virtual VB { int m2; };
struct VD : M1, M2 { int z; } vd;
struct G { int a[2]; B b; } g[2];

int i1 = S<&t.u.a + 1>::nope; // expected-error {{no member named 'nope' in 'S<&t.u.a + 1>'}}
int i2 = S<&t.u.b + 1>::nope; // expected-error {{no member named 'nope' in 'S<&t.u.b + 1>'}}
int i3 = S<ua.b + 2>::nope;   // expected-error {{no member named 'nope' in 'S<&ua.b[2]>'}}
int i4 = S<&s.a + 1>::nope;   // expected-error {{no member named 'nope' in 'S<&s.a + 1>'}}
int i5 = S<m[0] + 2>::nope;   // expected-error {{no member named 'nope' in 'S<&m[0][2]>'}}
int i6 = S<arr + 2>::nope;    // expected-error {{no member named 'nope' in 'S<&arr[2]>'}}
int i7 = S<&iv + 1>::nope;    // expected-error {{no member named 'nope' in 'S<&iv + 1>'}}
int i8 = S<static_cast<B *>(&d) + 1>::nope;// expected-error {{no member named 'nope' in 'S<&d + 1>'}}
int i9 = S<static_cast<const void *>(static_cast<VB *>(&vd))>::nope;// expected-error {{no member named 'nope' in 'S<&vd>'}}
int i10 = S<&vd.v>::nope;     // expected-error {{no member named 'nope' in 'S<&vd.VB::v>'}}
int i11 = S<&vd.m2>::nope;    // expected-error {{no member named 'nope' in 'S<&vd.M2::m2>'}}
int i12 = S<&d.x>::nope;      // expected-error {{no member named 'nope' in 'S<&d.B::x>'}}
int i13 = S<&arr + 1>::nope;  // expected-error {{no member named 'nope' in 'S<&arr + 1>'}}
int i14 = S<g[1].a + 2>::nope;// expected-error {{no member named 'nope' in 'S<&g[1].a[2]>'}}
int i15 = S<&g[1].b + 1>::nope;// expected-error {{no member named 'nope' in 'S<&g[1].b + 1>'}}
int i16 = S<(const void *)(&s.a + 1)>::nope;// expected-error {{no member named 'nope' in 'S<&s.a + 1>'}}
int i17 = S<&g[1] + 1>::nope; // expected-error {{no member named 'nope' in 'S<&g[2]>'}}
