// Abi tags with static locals, templates and internal linkage.
#define TAG(x) __attribute__((abi_tag(x)))
int sink(int);
struct TAG("t") T { int v; T() { sink(1); } };
struct TAG("u") U { int v; U() { sink(1); } };
template <class X> struct TAG("ct") CT { int g() { return 1; } X h() { return X(); } static T st;
    CT() { sink(1); } template <class Y> int m(Y) { return 1; } };
template <class X> T CT<X>::st;
template <class X> TAG("vt") int vt = sink(1);
TAG("sf") static int sfn(int) { return 1; }
TAG("sv") static int svn = sink(1);
TAG("cv") const int cvn = sink(1);
namespace {
    TAG("af") int afn(int) { return 1; }
    TAG("av") int avn = sink(1);
    struct TAG("ac") AC { int g() { return 1; } T h() { return T(); } };
    static int asv = sink(1);
    static int asf(int) { return 1; }
    static const int ascv = sink(2);
    struct SM { static const int k; static int j; static const T kt; };
    const int SM::k = sink(1);
    int SM::j = sink(1);
    const T SM::kt;
    extern int aext;
    int aext = sink(1);
    extern const int cext;
    const int cext = sink(1);
    inline int inl = sink(1);
    inline const int cinl = sink(1);
    constexpr int cx = 3;
    volatile int vol = sink(1);
    const volatile int cvol = sink(1);
    const int carr[2] = {sink(1), 2};
    const int* pc = &cx;
    const int* const cpc = &cx;
    int& rf = asv;
    const int& crf = carr[0];
    typedef const int CI;
    CI tci = sink(1);
}
inline T argloc(T* p) { static T s; static U u; return s; }
inline int argloc2(T* p) {
    static T s; static U u; static T arr[2]; static T* pt = p; return s.v + u.v + arr[0].v + pt->v;
}
inline T* retloc() { static T s; static U u; return &s; }
struct C {
    T m() { static T s; static U u; return s; }
    int n() { static T s; return s.v; }
    TAG("m") int o() { static T s; static int i = sink(1); return s.v + i; }
};
template <class X> inline int tl(X) { static X s; static T t; return s.v + t.v; }
template <class X> inline X tl2() { static X s; return s; }
CT<T>* fct(int) { return nullptr; }
T* gp;
T& gr = *gp;
const T gc;
T ga[2];
extern const T gec;
const T gec;
static T* sgp = gp;
int (*fpt)(T) = nullptr;
T (*fpt2)(int) = nullptr;
T (*ffp())(int) { return nullptr; }
T C::* mpt = nullptr;
int T::* mpt2;
T (&far())[2] { return ga; }
struct Op {
    operator T() { return T(); }
    operator int() { return 1; }
    explicit operator bool() const { return 1; }
    template <class X> operator X*() { return 0; }
    T operator+(T) { return T(); }
    T* operator->() { return 0; }
};
T operator-(Op, T) { return T(); }
bool operator==(Op, T) { return 1; }
T operator""_x(unsigned long long) { return T(); }
int use() {
    CT<int> c; c.g(); c.h(); c.m(1); c.m(T()); CT<T> d; d.g(); d.h(); fct(1); sfn(1); afn(1); AC a;
    a.g(); a.h(); asf(1); T t; argloc(&t); argloc2(&t); retloc(); C k; k.m(); k.n(); k.o(); tl(t);
    tl(U()); tl2<T>(); Op o; (T)o; (int)o; (bool)o; (T*)(char*)0; char* q = o; o + t;
    o.operator->(); o - t; o == t; 1_x;
    return vt<int> + svn + cvn + avn + asv + ascv + SM::k + SM::j + SM::kt.v + aext + cext + inl +
        cinl + cx + vol + cvol + carr[1] + *pc + *cpc + rf + crf + tci + gc.v + sgp->v +
        CT<int>::st.v;
}
// idle _ZN12_GLOBAL__N_12ACB2ac{C1,C2,D1,D2}Ev _ZN1C{C1,C2,C5,D1,D2,D5}Ev _ZN1TB1t{C1,C2,C5}EOS_
// idle _ZN1TB1t{C1,C2,C5}ERKS_ _ZN1TB1t{D1,D2,D5}Ev _ZN1UB1u{D1,D2,D5}Ev
// idle _ZN2CTB2ctI1TB1tE{D1,D2,D5}Ev _ZN2CTB2ctI1TB1tE2stE _ZN2CTB2ctIiE{D1,D2,D5}Ev
// idle _ZN2Op{C1,C2,C5}EOS_ _ZN2Op{C1,C2,C5}ERKS_ _ZN2Op{C1,C2,C5,D1,D2,D5}Ev _ZNK2OpcvbEv
// left _Z2vtIiE
// left _ZGV2vtIiE
// left _ZGVZ2tlI1TB1tEiT_E1sB1t
// left _ZGVZ2tlI1TB1tEiT_E1tB1t
// left _ZGVZ2tlI1UB1uEiT_E1sB1u
// left _ZGVZ3tl2I1TB1tET_vE1sB1t
// left _ZGVZ6arglocP1TB1tE1sB1t
// left _ZGVZ6retlocB1tvE1s
// left _ZGVZ7argloc2P1TB1tE1sB1t
// left _ZGVZ7argloc2P1TB1tE2ptB1t
// left _ZGVZ7argloc2P1TB1tE3arrB1t
// left _ZGVZN1C1mB1tEvE1s
// left _ZL2gc
// left _ZL3sgp
// left _ZN12_GLOBAL__N_12ACB2ac1hEv
// left _ZN12_GLOBAL__N_12SM2ktE
// left _ZN12_GLOBAL__N_1L2cxE
// left _ZN12_GLOBAL__N_1L3asfEi
// left _ZN12_GLOBAL__N_1L3asvE
// left _ZN12_GLOBAL__N_1L3cpcE
// left _ZN12_GLOBAL__N_1L3tciE
// left _ZN12_GLOBAL__N_1L4ascvE
// left _ZN12_GLOBAL__N_1L4carrE
// left _ZN12_GLOBAL__N_1L4cextE
// left _ZZ2tlI1TB1tEiT_E1sB1t
// left _ZZ2tlI1TB1tEiT_E1tB1t
// left _ZZ2tlI1UB1uEiT_E1sB1u
// left _ZZ3tl2I1TB1tET_vE1sB1t
// left _ZZ6arglocP1TB1tE1sB1t
// left _ZZ6retlocB1tvE1s
// left _ZZ7argloc2P1TB1tE1sB1t
// left _ZZ7argloc2P1TB1tE2ptB1t
// left _ZZ7argloc2P1TB1tE3arrB1t
// left _ZZN1C1mB1tEvE1s
