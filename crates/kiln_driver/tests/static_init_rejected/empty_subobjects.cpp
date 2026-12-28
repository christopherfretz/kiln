// The byte of a reference may lie beyond several enclosing objects.
struct A { const int &r; constexpr A(const int &x) : r(x) {} };
struct B0 { int o; };
struct B { int m; };
struct Q : B0, B { int n; };
struct AB { const B &r; constexpr AB(const B &x) : r(x) {} };
struct S { int y; Q x[0]; };
extern const S b[];
constexpr AB base(b[0].x[0]);
struct V { long n; int m[0]; };
struct W { long y; V x[0]; };
extern const W w[];
constexpr A nested(w[0].x[0].m[0]);
struct Deep { int n; W w[2]; };
struct Outer { int n; Deep d[2]; };
extern const Outer outer[];
constexpr A deep(outer[0].d[0].w[0].x[0].m[0]);
struct Aggregate { const B &r; }; constexpr Aggregate aggregate{b[0].x[0]};
struct Pad { int a[12]; }; struct Wide : Pad, Q { int tail; };
struct Row { char c; Wide x[0]; };
extern const Row rows[];
constexpr AB far_base(rows[0].x[0]);

// A nearby empty array counts only at its own offset and for its own type.
struct S1 { int n; int m; int x[0]; }; extern const S1 a1[];
constexpr A s1(a1[0].m);
struct S2 { int n; char x[0]; int m; }; extern const S2 a2[];
constexpr A s2(a2[0].m);
struct E { int z[0]; }; struct S3 { int n; E e[2]; }; extern const S3 a3[];
constexpr A s3(a3[0].e[0].z[0]);
struct I4 { int a[0]; int b; }; struct S4 { I4 x[2]; int m; }; extern const S4 a4[];
constexpr A s4(a4[0].m);
struct I5 { int k; int z[0]; }; struct S5 { int y; I5 i[2]; }; extern const S5 a5[];
constexpr A s5(a5[0].i[0].z[0]);
// These are valid references to nonempty arrays.
constexpr A valid(a5[0].i[0].k);
union U { int n; Q x[0]; }; extern const U a7[];
constexpr AB s7(a7[0].x[0]);
struct Full { int y; Q x[2]; }; extern const Full full[];
constexpr AB ok(full[0].x[0]);
constexpr A first(a1[0].n);

// The wide empty member reaches past the end of the two-element array.
// There is no third Small whose empty member could start at last.
struct Big { int v[3]; };
struct Small { Big a[0]; int b; };
struct Pair { Small x[2]; Big last; };
extern const Pair pairs[];
struct Ref { const Big &r; constexpr Ref(const Big &b) : r(b) {} };
constexpr Ref after(pairs[0].last);
