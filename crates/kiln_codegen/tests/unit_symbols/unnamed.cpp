// Unnamed classes and enumerations.
int sink(int);
template <class T> int take(T t) { return 1; }
struct { int q; } g1;
struct { struct { int x; } in; enum { a, b } e; } g2;
enum { e0, e1 };
typedef struct { int q; int m() { return 1; } } TD;
typedef enum { t0 } TE;
using UA = struct { int g() { return 2; } };
struct S {
    struct { int a; int m() { return 1; } } u1;
    struct { int a; int m() { return 1; } } u2;
    enum { x, y };
    union { int i; float f; };
    enum { z } ez;
    struct { struct { int m() { return 1; } } i; } n;
};
namespace n { struct { int q; } ng; enum { ne }; struct T { enum { k = 3 }; enum { kk = 4 }; }; }
template <class T> struct Tm {
    struct { T a; int m() { return 1; } } u;
    enum { v = sizeof(T) };
    enum { w } ew;
};
template <class T, T V> int val() { return 1; }
template <int N> int num() { return N; }
inline int fn() {
    struct { int m() { return 1; } } a; struct { int m() { return 1; } } b; enum { le } c = le;
    take(a); take(b); take(c); return a.m() + b.m();
}
int tdf(TD*, TE) { return 1; }
int tda(UA) { return 1; }
int use() {
    S s; Tm<int> t; TD td; UA ua; take(g1); take(g2.in); take(g2.e); take(e0); take(s.u1);
    take(s.u2); take(S::x); take(s.ez); take(s.n.i); take(n::ng); take(n::ne); take(n::T::k);
    take(n::T::kk); take(t.u); take(Tm<int>::v); take(t.ew); td.m(); ua.g(); take(td); take(ua);
    take(t0); tdf(&td, t0); tda(ua); s.u1.m(); s.u2.m(); s.n.i.m(); t.u.m(); num<S::y>();
    num<n::T::k>(); val<decltype(S::x), S::x>(); return fn();
}
// idle _Z4sinki
// left _Z3tda8._anon_7
// left _Z3valIN1SUt1_ELS1_0EEiv
// left _Z4takeI8._anon_0EiT_
// left _Z4takeI8._anon_4EiT_
// left _Z4takeI8._anon_7EiT_
// left _Z4takeIN1n9._anon_15EEiT_
// left _Z4takeIN1n9._anon_16EEiT_
// left _Z4takeIN8._anon_1Ut0_EEiT_
// left _Z4takeIN8._anon_1Ut_EEiT_
// left _ZN8._anon_71gEv
