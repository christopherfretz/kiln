// Guards and thread-local initialization, of variables some code initializes and of others.
int sink(int);
struct D { D(); ~D(); int v; };
struct Tr { int a; };
struct Cx { int v; constexpr Cx(int x) : v(x) {} };
struct Cd { int v; constexpr Cd() : v(1) {} ~Cd(); };
struct __attribute__((abi_tag("t"))) T { int v; };
constexpr int ce(int x) { return x * 2; }
inline int f1() { static int s = 3; return ++s; }
inline int f2() {
    static const int s = 3; static int z; static Tr t; static Tr t2 = {4}; static Cx c(3);
    static constexpr Cx cc(4); static const char* p = "x"; static int arr[3] = {1, 2, 3};
    static int k = ce(4); static int* q = &z;
    return s + ++z + t.a + t2.a + c.v + cc.v + *p + arr[1] + k + *q;
}
inline int f3() { static Cd c; static D d; static int n = sink(1); return c.v + d.v + n; }
int f4() { static int s = 3; static Cd c; return ++s + c.v; }
inline int f5() {
    static thread_local int s = 3; static thread_local int z; static thread_local Cx c(1);
    static thread_local Cd d; return ++s + ++z + c.v + d.v;
}
template <class X> int f6(X x) {
    static X s = 3; static X n = sink(1); static X z; return ++s + n + ++z;
}
inline int plain = 3;
inline Cx cx(3);
inline Cd cd;
inline int dyn = sink(1);
inline const int cst = 5;
inline int zr;
inline Tr tr;
inline T tg{};
template <class X> X vt = 3;
template <class X> X vd = sink(1);
template <class X> X vz;
template <class X> constexpr X vc = 4;
template <class X> struct M {
    static X s;
    static inline X i = 3;
    static X d;
    static thread_local X t;
    static thread_local X td;
};
template <class X> X M<X>::s = 4;
template <class X> X M<X>::d = sink(1);
template <class X> thread_local X M<X>::t = 3;
template <class X> thread_local X M<X>::td = sink(1);
thread_local int tl = 3;
static thread_local int tls = 3;
thread_local int tz;
thread_local Cx tcx(3);
thread_local Cd tcd;
thread_local int td = sink(1);
inline thread_local int tin = 3;
inline thread_local int tid = sink(3);
extern thread_local int te;
thread_local D tdd;
extern thread_local constinit int tci;
thread_local constinit int tcc = 4;
static thread_local Cd tcs;
namespace { thread_local int an = 3; }
struct S {
    static inline int m = 4;
    static thread_local int tm;
    static inline thread_local int tim = 4;
    static thread_local Cd tmd;
};
thread_local int S::tm = 3;
thread_local Cd S::tmd;
int use() {
    return f1() + f2() + f3() + f4() + f5() + f6(1) + plain + cx.v + cd.v + dyn + cst + zr + tr.a +
        tg.v + vt<int> + vd<int> + vz<int> + vc<int> + M<int>::s + M<int>::i + M<int>::d +
        M<int>::t + M<int>::td + tl + tls + tz + tcx.v + tcd.v + td + tin + tid + te + tdd.v + tci +
        tcc + tcs.v + an + S::m + S::tm + S::tim + S::tmd.v;
}
// idle _Z2cei
// idle _Z2vcIiE
// idle _ZN1DC2Ev
// idle _ZN1DD2Ev
// idle _ZN2CdC1Ev
// idle _ZN2CdC2Ev
// idle _ZN2CdC5Ev
// idle _ZN2CdD2Ev
// idle _ZN2CxC1Ei
// idle _ZN2CxC2Ei
// idle _ZN2CxC5Ei
// idle _ZZ2f2vE1s
// idle _ZZ2f2vE2cc
// idle cst
