// Internal linkage and unnamed namespaces.
int sink(int);
namespace n { struct __attribute__((abi_tag("t"))) T { int v; T() { sink(1); } }; }
namespace {
    struct A {
        int q;
        A() { sink(1); }
        ~A() { sink(2); }
        int m(A*) { return 1; }
        static int sm;
        struct In { int g() { return 1; } };
        n::T tg() { return {}; }
        template <class T> int mt(T) { return 1; }
    };
    int A::sm = sink(1);
    int av = sink(2);
    const int ac = sink(3);
    constexpr int acc = 4;
    const A aca;
    int af(A*) { return 1; }
    n::T atg(int) { return {}; }
    n::T atv;
    enum E { e0 };
    int ae(E) { return 1; }
    namespace deep {
        int dv = sink(2);
        const int dc = sink(3);
        int df() { return 1; }
        struct D { int g() { return 1; } };
    }
    template <class T> struct AT { int g(T*) { return 1; } static int s; static const int cs; };
    template <class T> int AT<T>::s = sink(1);
    template <class T> const int AT<T>::cs = sink(1);
    template <class T> int aft(T) { return 1; }
    template <class T> T avt = sink(1);
    template <class T> const T avct = sink(1);
    template <> int aft<char>(char) { return 2; }
}
namespace n {
    namespace {
        int nv = sink(1);
        const int nc = sink(1);
        int nf(A*) { return 1; }
        struct NA { int g() { return 1; } };
    }
    static int ns = sink(1);
    static const int nsc = sink(1);
    const int nic = sink(1);
    static int nsf(int) { return 1; }
}
static int sv = sink(1);
static const int scv = sink(1);
const int icv = sink(1);
static int sf(int) { return 1; }
static n::T stg(int) { return {}; }
static n::T stv;
static n::T starg(n::T) { return {}; }
const n::T ctv;
template <class T> static int sft(T) { return 1; }
template <class T> static T svt = sink(1);
template <class T> const T cvt = sink(1);
template <class T> static n::T sftt(T) { return {}; }
template <class T> int ext(T*) { return 1; }
template <class T> struct Ext { int g() { return 1; } Ext() { sink(1); } static T s; };
template <class T> T Ext<T>::s;
template <int* P> int pt() { return *P; }
template <int (*F)(int)> int fp() { return F(1); }
static int withs(int x) {
    static int c = sink(x); static const int cc = sink(x); static n::T t; return c + cc + t.v;
}
namespace {
    int withas(int x) {
        static int c = sink(x); static const int cc = sink(x); struct L { int g() { return 1; } } l;
        return c + cc + l.g();
    }
    inline int wi() { static int c = sink(1); return c; }
}
int use() {
    A a; A::In i; deep::D d; AT<int> t; AT<A> ta; n::NA na; a.m(&a); a.tg(); a.mt(1); a.mt(a);
    i.g(); d.g(); t.g(0); ta.g(0); na.g(); af(&a); atg(1); ae(e0); deep::df(); aft(1); aft('c');
    aft(a); n::nf(&a); n::nsf(1); sf(1); stg(1); starg(n::T()); sft(1); sft(a); sftt(1); ext(&a);
    ext((n::NA*)0); Ext<A> ea; ea.g(); Ext<A>::s.m(0); Ext<E> ee; ee.g(); pt<&av>(); pt<&sv>();
    pt<&deep::dv>(); fp<sf>(); fp<n::nsf>(); withs(1); withas(1); wi();
    return av + ac + acc + aca.q + atv.v + deep::dv + deep::dc + A::sm + AT<int>::s + AT<int>::cs +
        avt<int> + avct<int> + n::nv + n::nc + n::ns + n::nsc + n::nic + sv + scv + icv + stv.v +
        ctv.v + svt<int> + cvt<int>;
}
// idle _ZN12_GLOBAL__N_11A{C1,C2}ERKS0_ _ZN12_GLOBAL__N_11A2In{C1,C2,D1,D2}Ev
// idle _ZN12_GLOBAL__N_12ATINS_1AEE{C1,C2,D1,D2}Ev _ZN12_GLOBAL__N_12ATINS_1AEE1sE
// idle _ZN12_GLOBAL__N_12ATINS_1AEE2csE _ZN12_GLOBAL__N_12ATIiE{C1,C2,D1,D2}Ev
// idle _ZN12_GLOBAL__N_14deep1D{C1,C2,D1,D2}Ev _ZN1n12_GLOBAL__N_12NA{C1,C2,D1,D2}Ev
// idle _ZN1n1TB1t{C1,C2,C5}EOS0_ _ZN1n1TB1t{C1,C2,C5}ERKS0_ _ZN1n1TB1t{D1,D2,D5}Ev
// idle _ZN3ExtIN12_GLOBAL__N_11AEE{D1,D2}Ev _ZN3ExtIN12_GLOBAL__N_11EEE{D1,D2}Ev
// idle _ZN3ExtIN12_GLOBAL__N_11EEE1sE _ZZN12_GLOBAL__N_16withasEiEN1L{C1,C2,D1,D2}Ev
// left _Z3sftIN12_GLOBAL__N_11AEEiT_
// left _Z3sftIiEiT_
// left _Z3svtIiE
// left _Z4sfttIiEN1n1TB1tET_
// left _ZGVZL5withsiE1t
// left _ZL3ctv
// left _ZL3stgi
// left _ZL3stv
// left _ZN12_GLOBAL__N_11A2tgEv
// left _ZN12_GLOBAL__N_13atgEi
// left _ZN12_GLOBAL__N_13atvE
// left _ZN12_GLOBAL__N_14deepL2dcE
// left _ZN12_GLOBAL__N_1L2acE
// left _ZN12_GLOBAL__N_1L3acaE
// left _ZN12_GLOBAL__N_1L3accE
// left _ZN1n12_GLOBAL__N_1L2ncE
// left _ZZL5withsiE1t
