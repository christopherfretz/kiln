// [expr.mptr.oper]/6, [temp.type]/2.4, Itanium C++ ABI 5.1.5.4: the
// glvalue `u.*pm` designates the union member `pm` names, so a pointer
// template argument formed from it (`(u.*pm) + 1`, `&(u.*pm)`) carries
// that member's union selector, as `&u.b` would: one past the end of `b`
// is not `&u.a[1]`, though both have one address (WP-3903). Directly,
// through an anonymous union, through a non-primary base, through a
// struct member and through nested unions.
template <const int *> int ei() { return 0; }
template <auto> int ev() { return 0; }

union U1 { int a[2]; int b[1]; } u;
constexpr int (U1::*pm)[1] = &U1::b;
template int ei<(u.*pm) + 1>();
template int ei<&u.a[1]>();
template int ev<&(u.*pm)>();
template int ev<&u.a>();

struct S { int h; union { int a[2]; int b[1]; }; } s;
constexpr int (S::*spm)[1] = &S::b;
template int ei<(s.*spm) + 1>();
template int ei<&s.a[1]>();

struct B0 { int pad; };
struct D : B0, S {} d;
constexpr int (D::*dpm)[1] = &S::b;
template int ei<(d.*dpm) + 1>();
template int ei<&d.a[1]>();

struct In { int b[1]; };
union U3 { int a[2]; In s; } u3;
constexpr In U3::*ipm = &U3::s;
template int ei<(u3.*ipm).b + 1>();
template int ei<&u3.a[1]>();

union Inner { int a[3]; int b[1]; };
union Outer { int c[4]; Inner i; } o;
constexpr Inner Outer::*opm = &Outer::i;
constexpr int (Inner::*ipm2)[1] = &Inner::b;
template int ei<((o.*opm).*ipm2) + 1>();
template int ei<&o.c[1]>();
template int ei<&o.i.a[1]>();
