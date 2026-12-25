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
