// Template arguments of integral, enumeration, pointer, reference and member pointer type.
int sink(int);
namespace n {
    enum class E : unsigned char { a, b };
    enum U { u0 = -1, u1 };
    struct S { int m; int f() const { return m; } static int st; enum I { i0, i1 }; };
    int S::st = 1;
}
int gx;
int gf(int x) { return x; }
static int sx;
static int sf(int x) { return x; }
namespace n { extern const int cx = 3; int nf(S*) { return 1; } }
template <class T, int N> struct Arr {
    T v[N];
    Arr() { sink(N); }
    ~Arr() { sink(1); }
    T& at(int i) { return v[i]; }
    Arr& self() { return *this; }
    static int count;
};
template <class T, int N> int Arr<T, N>::count = sink(N);
template <n::E X> int en() { return sink(int(X)); }
template <n::U X> int un() { return sink(int(X)); }
template <n::S::I X> int in() { return sink(int(X)); }
template <bool B> int bo() { return B; }
template <long long L> int ll() { return sink(int(L)); }
template <unsigned long L, char C, char16_t D, signed char F> int ul() { return sink(C); }
template <int* P> int ptr() { return P != nullptr; }
template <int& P> int ref() { return P; }
template <const int& P> int cref() { return P; }
template <int (*F)(int)> int fn() { return F ? F(1) : 0; }
template <int (&F)(int)> int fr() { return F(1); }
template <int (*F)(n::S*)> int fn2() { return F(nullptr); }
template <int n::S::*M> int mp(n::S& s) { return s.*M; }
template <int n::S::*M> int mpn(n::S& s) { return 1; }
template <int (n::S::*M)() const> int mf(n::S& s) { return (s.*M)(); }
template <decltype(nullptr) N> int np() { return 1; }
template <class T, int N> int sum(Arr<T, N>& a) { return sink(a.at(0)); }
template <int N> Arr<long, N> mk() { return {}; }
template <int N> struct K {
    struct In { int q; int g(In*) { return N; } };
    template <int M> int h(Arr<int, M>&) { return M + N; }
};
template <int N> int sv() { static int s = sink(N); return s; }
template <int N> int vt = sink(N);
int use(n::S& s) {
    Arr<int, 3> a; Arr<Arr<int, 3>, 2> b; Arr<n::S, -0> *z = nullptr; (void)z; K<5>::In in1{};
    K<5> k;
    return en<n::E::b>() + un<n::u0>() + un<n::u1>() + in<n::S::i1>() + bo<true>() + bo<false>() +
        ll<-5>() + ll<(-9223372036854775807LL-1)>() + ul<18446744073709551615ul, 'x', u'y', -3>() +
        ptr<&gx>() + ptr<nullptr>() + ptr<&n::S::st>() + ref<gx>() + ref<n::S::st>() +
        cref<n::cx>() + fn<gf>() + fn<nullptr>() + fr<gf>() + fn2<n::nf>() + mp<&n::S::m>(s) +
        mpn<nullptr>(s) + mf<&n::S::f>(s) + np<nullptr>() + sum(a) + mk<4>().at(1) + in1.g(&in1) +
        k.h(a) + sv<7>() + vt<9> + b.self().at(1).at(2) + Arr<int, 3>::count + ptr<&sx>() +
        fn<sf>();
}
// idle _ZN1KILi5EE{C1,C2,C5,D1,D2,D5}Ev _ZN1KILi5EE2In{D1,D2,D5}Ev
// idle _ZN3ArrIS_IiLi3EELi2EE{C1,C2,C5}ERKS1_ _ZN3ArrIS_IiLi3EELi2EE5countE
// idle _ZN3ArrIiLi3EE{C1,C2,C5}ERKS0_ _ZN3ArrIiLi3EE4selfEv _ZN3ArrIlLi4EE{C1,C2,C5}ERKS0_
// idle _ZN3ArrIlLi4EE4selfEv _ZN3ArrIlLi4EE5countE
// left _Z2npILDnEEiv
