struct A { const int &r; int k; constexpr A(const int &x) : r(x), k(3) {} };
struct I { int n; int m; int x[0]; };
struct S { I s[2]; };
extern const S a[];
A data(a[0].s[1].m);
struct T { int y[2]; int z; };
extern const T b[];
int past = __builtin_constant_p(A(b[0].y[2]).k);
int inside = __builtin_constant_p(A(b[0].y[1]).k);
