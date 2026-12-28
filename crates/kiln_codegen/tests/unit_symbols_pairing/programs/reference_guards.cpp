// Guards of references.
struct D { int x; D(int); ~D(); }; struct P { int x; }; int sink(int); int& rs(int);
inline const D& rd = D{1}; inline int& ri = rs(1); inline const int& rt = sink(1);
inline const P& rp = P{sink(1)}; inline D&& rr = D{2};
struct G { int x; ~G(); }; __attribute__((used)) inline const G& rg = G{1};
inline float ex = __builtin_expf(1.0f);
template <class T> const T& vt = T{1};
template <class T> struct M { static const T& r; static inline const T& i = T{1}; };
template <class T> const T& M<T>::r = T{1};
struct S { static inline const D& m = D{3}; };
thread_local const D& td = D{1}; inline thread_local const D& tid = D{1};
thread_local int& tri = rs(1); extern thread_local int& tex;
template <class T> thread_local const T& tvt = T{1};
inline const void* f() { static const D& a = D{1}; static int& b = rs(1);
    static const int& c = sink(1); static thread_local const D& e = D{4};
static const int& k = 3; return &a + (&b == &c) + (&e == &a) + k; }
const void* g() { static const D& a = D{1}; return &a; }
const void* use() { static const void* v[] = { &rd, &rg, &ri, &rt, &rp, &rr, &ex, &vt<D>,
    &M<D>::r, &M<D>::i, &S::m, &td, &tid, &tri, &tex, &tvt<D>, f(), g() }; return v; }
// idle _ZGV2ex _ZN1D{C1,C2,C5}ERKS_ _ZN1DC2Ei _ZN1DD2Ev _ZN1GD2Ev _ZZ1fvE1k
// left _ZGV2rd
// left _ZGV2rd_
// left _ZGV2rg_
// left _ZGV2ri
// left _ZGV2rp
// left _ZGV2rr
// left _ZGV2rr_
// left _ZGV2rt
// left _ZGV2vtI1DE
// left _ZGV2vtI1DE_
// left _ZGV3tid
// left _ZGV3tid_
// left _ZGV3tvtI1DE
// left _ZGV3tvtI1DE_
// left _ZGVN1MI1DE1iE
// left _ZGVN1MI1DE1iE_
// left _ZGVN1MI1DE1rE
// left _ZGVN1MI1DE1rE_
// left _ZGVN1S1mE
// left _ZGVN1S1mE_
// left _ZGVZ1fvE1a
// left _ZGVZ1fvE1b
// left _ZGVZ1fvE1c
// left _ZGVZ1fvE1e
// left _ZGVZ1gvE1a
// left _ZTH2td
// left _ZTH2td_
// left _ZTH3tex
// left _ZTH3tid
// left _ZTH3tid_
// left _ZTH3tri
// left _ZTH3tvtI1DE
// left _ZTH3tvtI1DE_
// left _ZTW2td
// left _ZTW3tex
// left _ZTW3tid
// left _ZTW3tri
// left _ZTW3tvtI1DE
