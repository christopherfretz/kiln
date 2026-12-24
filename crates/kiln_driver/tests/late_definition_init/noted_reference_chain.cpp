// References bound through a reference that divides by zero, and what reads
// them, in any order.
struct A { int n;
constexpr A(int i) : n(i) {} };
constexpr int arr[2] = {3, 4};
const int &r = arr[1.0 / 0.0 > 0];
const int &r2 = r;
const int &r3 = r2;
struct W { const int *a, *b, *c;
constexpr W(const int *x, const int *y, const int *z) : a(x), b(y), c(z) {} };
W w1(&r, &r2, &r3);
W w2(&r3, &r2, &r);
W w3(&r2, &r, &r2);
W w4 = {&r3, &r3, &r};
int s = r3 + r + r2;
int cp = __builtin_constant_p(r3) + 2 * __builtin_constant_p(r);

struct V { int a = r3, b = r, c = r2; };
V v;
V v1{};
V v2[2];
V v3[2] = {{}, {}};
const V cv;
const V &rv = cv;
int rvc = rv.c;

const int cst = r3;
int via = cst;
const double cd = r2;
double vd = cd;
struct U { double q = cd; int z = cst; };
U u1{};
struct Q { const int *k = &r2; int j = r; };
const int *const pc = &r3;
Q q1{pc, *pc};
struct T { const int *k = pc; int j = *pc; };
T t1{};
template <class X> const X &tr = arr[1.0 / 0.0 > 0];
struct Y { int i = tr<int>; const int *j = &tr<int>; };
Y y;
int ty = tr<int>;
struct Z { static const int &m; int i = m; };
const int &Z::m = arr[1.0 / 0.0 > 0];
Z z;
Z z1{};
int zz = Z::m;
int f(int i) { const int &l = arr[1.0 / 0.0 > 0];
static V sv;
static const int &sr = r;
static struct { int o = sr; } so;
return l + sv.a + so.o + i;
}
auto lam = [] { return r; };
int cl = lam();
struct LL { int i = [] { return r2; }();
};
LL ll;
LL ll1{};
constexpr int by(const int &x) { return x; } int b1 = by(r);
struct BB { int i = by(r); int j = by(r2) + by(r); };
BB bb;
BB bb1{};
constexpr const int &idr(const int &x) { return x; } const int &b2 = idr(r);
const int &b3 = idr(r2);
struct CC { const int &i = idr(r); int j = idr(r3) ; };
CC ccc;
int b4 = b3;
int main() {
  int n = *w1.c + *w2.a + *w3.b + *w4.a + s + cp + v.c + v1.c + v2[1].c + v3[1].c + cv.b + rvc + via + int(vd);
  n += u1.z + *q1.k + q1.j + t1.j + y.i + *y.j + ty + z.i + z1.i + zz + f(1) + cl + ll.i + ll1.i + b1 + bb.j;
  return n + bb1.i + b2 + b3 + ccc.i + ccc.j + b4;
}
