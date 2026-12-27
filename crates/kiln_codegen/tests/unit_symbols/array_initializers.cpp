// The elements a brace list leaves out may run code.
int sink(int);
struct S { int v; S() : v(sink(1)) {} };
struct K { int v; constexpr K() : v(1) {} };
struct A { int a; int b = sink(2); };
struct A2 { int a; S s; };
inline S ra[3] = {}; inline K rk[2] = {}; inline A rb[3] = {{1}}; inline A2 rc = {1}; inline A2 rd[2] = {{1}};
struct B0 { int q; }; struct B1 : B0 { int r; }; inline B1 re = {{1}, 2}; inline B1 rf[2] = {{{1}, 2}};
union U { int i; double d; }; inline U ru = {1};
inline int rz[4] = {1}; inline int zz[4] = {}; inline int sc{}; inline const char* cs = "x"; inline char ca[] = "abc";
void* use() { static void* v[] = {ra, rk, rb, &rc, rd, &re, rf, &ru, rz, zz, &sc, &cs, ca}; return v; }
// idle _ZN1KC1Ev
// idle _ZN1KC2Ev
// idle _ZN1KC5Ev
