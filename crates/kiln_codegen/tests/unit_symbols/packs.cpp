// Argument packs and pack expansions.
int sink(int);
using size = unsigned long;
namespace lib {
    template <class T, T... I> struct ints {};
    template <size... I> using sizes = ints<size, I...>;
    template <class A, class B> struct pair { using first_type = A; A a; B b; };
}
namespace n {
    struct S { int q; };
    template <class... T> struct Tup {
        int g() { return sizeof...(T); }
        Tup() { sink(1); }
        ~Tup() { sink(1); }
        template <class... U> int m(U...) { return 1; }
        template <class... U> Tup& as(const Tup<U...>&) { return *this; }
        template <size I> int at() { return I; }
    };
}
template <class... T> int f1(T... t) { return sizeof...(T); }
template <class... T> int f2(T&&... t) { return sizeof...(T); }
template <class H, class... T> int f3(H h, T*... t) { return 1; }
template <class... T> int f4(n::Tup<T...>&) { return 1; }
template <class... T> n::Tup<T...> f5(T...) { return {}; }
template <class... T> n::Tup<T*...>* f6(n::Tup<T>*...) { return nullptr; }
template <size... I> int f7(lib::sizes<I...>) { return sizeof...(I); }
template <class T, size... I> int f8(T, lib::ints<size, I...>) { return 1; }
template <int... N> int f9() { return sizeof...(N); }
template <class... A, class... B> int g1(n::Tup<A...>, n::Tup<B...>) { return 1; }
template <class... A, class B> int g2(n::Tup<A...>, B) { return 1; }
template <class... A> int g3(lib::pair<A, int>...) { return 1; }
template <class... A> int g4(int (*)(A...)) { return 1; }
template <class R, class... A> int g5(R (*)(A...), A...) { return 1; }
template <class... A> int g6(typename lib::pair<A, int>::first_type... a) { return 1; }
template <class... A> auto g7(A... a) -> decltype(sink(a...)) { return 1; }
template <template <class...> class TT, class... A> int g8(TT<A...>*) { return 1; }
template <class... T> struct Rec;
template <class H, class... T> struct Rec<H, T...> : Rec<T...> {
    int g(H, Rec<T...>*) { return 1; }
};
template <> struct Rec<> {};
template <class T> struct Mem {
    template <class... U> Mem(U... u) { sink(1); }
    template <class... U> int e(U&&... u) { return 1; }
    template <int... I> int i() { return 1; }
    int fixed(n::Tup<T, T>) { return 1; }
};
template <class... T> int vt = sink(sizeof...(T));
int cb(int) { return 1; }
int use() {
    n::Tup<int, char> t; n::Tup<> e; n::Tup<n::S, n::Tup<int>, n::S*> c; t.g(); e.g(); c.g(); t.m();
    t.m(1, 'c', t); t.as(c); t.at<1>(); f1(); f1(1, 'c'); int i = 0; f2(i, 2); f2(n::S()); f3(1);
    f3(1, &i, &i); f4(t); f4(e); f5(1, 'c'); f5(); f6<int, char>(nullptr, nullptr);
    f7(lib::sizes<0, 1, 2>()); f7(lib::sizes<>()); f8(1, lib::sizes<0, 1>()); f9<1, 2, 3>(); f9<>();
    g1(t, e); g1(t, c); g2(t, 1); g3(lib::pair<int, int>(), lib::pair<char, int>()); g4(cb);
    g5(cb, 1); g6<int, char>(1, 'c'); g7(1); g8(&t); Rec<int, char> r; r.g(1, 0);
    Mem<int> m(1, 'c'); Mem<int> m2; m.e(i, 1); m.e(); m.i<1, 2>(); m.fixed(n::Tup<int, int>());
    return vt<> + vt<int, char>;
}
// idle _ZN1n1S{C1,C2,C5}Ev _ZN1n3TupIJEE{C1,C2,C5}ERKS1_
// idle _ZN1n3TupIJNS_1SENS0_IJiEEEPS1_EE{C1,C2,C5}ERKS4_ _ZN1n3TupIJiEE{C1,C2,C5,D1,D2,D5}Ev
// idle _ZN1n3TupIJiEE1gEv _ZN1n3TupIJicEE{C1,C2,C5}ERKS1_ _ZN1n3TupIJiiEE1gEv
// idle _ZN3MemIiE{C1,C2,C5}EOS0_ _ZN3MemIiE{C1,C2,C5}ERKS0_ _ZN3MemIiE{D1,D2,D5}Ev
// idle _ZN3RecIJEE{C1,C2,C5,D1,D2,D5}Ev _ZN3RecIJcEE{C1,C2,C5,D1,D2,D5}Ev _ZN3RecIJcEE1gEcPS_IJEE
// idle _ZN3RecIJicEE{C1,C2,C5,D1,D2,D5}Ev _ZN3lib4intsImJEE{C1,C2,C5}Ev
// idle _ZN3lib4intsImJLm0ELm1EEE{C1,C2,C5}Ev _ZN3lib4intsImJLm0ELm1ELm2EEE{C1,C2,C5}Ev
// idle _ZN3lib4pairIciE{C1,C2,C5}Ev _ZN3lib4pairIiiE{C1,C2,C5}Ev
// left _Z2f7IJEEiN3lib4intsImJXspT_EEEE
// left _Z2f9IJEEiv
// left _Z2g7IJiEEDTcl4sinkspfp_EEDpT_
// left _Z2g8IN1n3TupEJicEEiPT_IJDpT0_EE
