// An array of 0 elements has an end, which its first element is past.
struct S { const int &m; constexpr S(const int &x) : m(x) {} };
struct A { const int &m; };
int z[0];
struct Z { int n; int a[0]; } zz;
constexpr S constructed(z[0]);
constexpr A aggregate{z[0]};
constexpr S member(zz.a[0]);
constexpr int allocated(int n) { int *p = new int[n]; int &r = *p; (void)r; delete[] p; return 5; }
constexpr int none = allocated(0);
constexpr int one = allocated(1);
// So does one inside an element of an array whose bound comes later.
struct M { int n; int a[0]; };
struct E {};
struct F { E e[0]; };
struct G { const E &m; constexpr G(const E &x) : m(x) {} };
extern const int rows[][0], planes[][2][0], boxes[][0][3], pairs[][2];
extern const M ms[];
extern const F fs[];
constexpr S row(rows[0][0]);
constexpr S plane(planes[0][0][0]);
constexpr S box(boxes[0][0][0]);
constexpr S member_later(ms[0].a[0]);
constexpr G class_later(fs[0].e[0]);
constexpr A aggregate_later{rows[0][0]};
constexpr S pair(pairs[0][0]);
constexpr S before(ms[0].n);
struct N { int n; int a[0]; char after; };
struct B { int first; };
struct D : B, E { int own; N inner[2]; };
struct P { const B &m; constexpr P(const B &x) : m(x) {} };
extern const N ns[];
extern const D ds[];
constexpr S not_after(ns[0].a[0]);
constexpr S inside(ds[0].inner[0].a[0]);
constexpr P base(ds[0]);
constexpr G empty_base(ds[0]);
constexpr S of_base(ds[0].first), own(ds[0].own), nested(ds[0].inner[0].n);
// Valid, but at 22 only the address of `after` is known, which is that of `a[0]`.
struct O { int n; int a[0]; int after; };
extern const O os[];
constexpr S after(os[0].after);
