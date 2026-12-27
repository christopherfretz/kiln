// Function, array and member pointer types.
int sink(int);
namespace n {
    struct S {
        int q;
        int f(int) { return 1; }
        int g() const { return 1; }
        void nx() noexcept {}
        int vv(int, ...) { return 1; }
        int* p;
        int arr[3];
        int rq() & { return 1; }
        int rr() && { return 1; }
        int cv() const volatile { return 1; }
    };
    enum E { e };
    template <class T> struct Fn;
    template <class R, class... A> struct Fn<R(A...)> {
        R operator()(A... a) const { return R(); }
        template <class F> Fn(F f) { sink(1); }
        int g(R (*)(A...)) { return 1; }
    };
}
int f1(int (*)(int), void (*)()) { return 1; }
int f2(int (&)(n::S*, n::S)) { return 1; }
int f3(int (n::S::*)(int)) { return 1; }
int f4(int (n::S::*)() const, int n::S::*) { return 1; }
int f5(void (*)() noexcept) { return 1; }
int f6(void (n::S::*)() noexcept) { return 1; }
int f7(int (*)(int, ...), int (n::S::*)(int, ...)) { return 1; }
int f8(int (*)(int (*)(int), int (*(*)(char))(int))) { return 1; }
int f9(int (n::S::*)() &, int (n::S::*)() &&, int (n::S::*)() const volatile) { return 1; }
int a1(int (&)[3]) { return 1; }
int a2(int (*)[3][4], const int (&)[2]) { return 1; }
int a3(int (&)[]) { return 1; }
int a4(int[3], n::S (*)[2]) { return 1; }
int a5(n::S* (&)[2], int* n::S::*, int (n::S::*)[3]) { return 1; }
int a6(const n::S (&)[1], n::S (&)[1]) { return 1; }
template <class T> int t(T) { return 1; }
template <class T> int tr(T&) { return 1; }
template <class T, int N> int ta(T (&)[N]) { return N; }
template <class T, class C> int tm(T C::*) { return 1; }
template <class R, class C, class... A> int tmf(R (C::*)(A...)) { return 1; }
template <class R, class C, class... A> int tmfc(R (C::*)(A...) const, A...) { return 1; }
template <class R, class... A> int tf(R (*)(A...)) { return 1; }
template <class T> int tx() { return 1; }
template <class T> int tar(T (&)[3], const T (*)[2]) { return 1; }
template <class T> int tfn(int (*)(T), T (*)(int), T (&)(T*)) { return 1; }
template <class T> int tfr(T&&) { return 1; }
template <class T> struct X { int g() { return 1; } X() { sink(1); } T* p; };
int gi(int) { return 1; }
void gv() {}
int gs(n::S*, n::S) { return 1; }
int arr[3];
char carr[2];
const char cc[2] = {};
int arr2[2][3];
extern "C" { typedef int cfp(int); }
int ec(cfp*) { return 1; }
void (*sig(int, void (*)(int)))(int) { return nullptr; }
using Alias = int(int);
typedef void MemF(int) const;
int al(Alias*, Alias&) { return 1; }
int nxt(void (*)(int) noexcept, int (*)(void (*)() noexcept)) { return 1; }
int use() {
    n::S s; f1(gi, gv); f2(gs); a1(arr); t(gi); t(&gv); tr(gi); tr(arr); t(&n::S::f); t(&n::S::q);
    t(&n::S::g); t(&n::S::nx); t(&n::S::vv); t(&n::S::arr); ta(arr); ta(cc); ta(arr2); tm(&n::S::q);
    tm(&n::S::f); tmf(&n::S::f); tmfc(&n::S::g); tf(gi); tf(gv); tx<int(int)>(); tx<void()>();
    tx<int(int, ...)>(); tx<int[3]>(); tx<const int[3]>(); tx<int[]>(); tx<n::S(n::S*, n::E)>();
    tx<void() const>(); tx<MemF>(); tx<int() noexcept>(); tx<int(&)(int)>(); tx<int(*const)(int)>();
    tx<int() &>(); X<int(int)> x; x.g(); X<int[2]> y; y.g(); X<void (n::S::*)(int)>().g();
    X<int n::S::*>().g(); n::Fn<int(int)> fn(gi); fn(1); fn.g(gi);
    n::Fn<n::S(n::S*, int)> fs([](n::S*, int) { return n::S(); }); fs(&s, 1); n::Fn<void()> fv(gv);
    fv(); tfr(gi); tfr(arr); tfr("ab"); t("ab"); tr("ab"); return 0;
}
// idle _ZN1XIA2_iE{D1,D2,D5}Ev _ZN1XIFiiEE{D1,D2,D5}Ev _ZN1n1S{C1,C2,C5,D1,D2,D5}Ev
// idle _ZN1n2FnIFNS_1SEPS1_iEE1gEPS3_ _ZN1n2FnIFNS_1SEPS1_iEE{C1,C2,C5}EOS4_
// idle _ZN1n2FnIFNS_1SEPS1_iEE{C1,C2,C5}ERKS4_ _ZN1n2FnIFNS_1SEPS1_iEE{D1,D2,D5}Ev
// idle _ZN1n2FnIFiiEE{C1,C2,C5}EOS2_ _ZN1n2FnIFiiEE{C1,C2,C5}ERKS2_ _ZN1n2FnIFiiEE{D1,D2,D5}Ev
// idle _ZN1n2FnIFvvEE1gEPS1_ _ZN1n2FnIFvvEE{C1,C2,C5}EOS2_ _ZN1n2FnIFvvEE{C1,C2,C5}ERKS2_
// idle _ZN1n2FnIFvvEE{D1,D2,D5}Ev _ZNO1n1S2rrEv _ZNR1n1S2rqEv _ZNVK1n1S2cvEv
// idle _ZZ3usevENKUlPN1n1SEiE_clES1_i _ZZ3usevENKUlPN1n1SEiE_cvPFS0_S1_iEEv
// idle _ZZ3usevENUlPN1n1SEiE_4_FUNES1_i _ZZ3usevENUlPN1n1SEiE_{D1,D2}Ev
