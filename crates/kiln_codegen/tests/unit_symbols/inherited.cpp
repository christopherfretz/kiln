// Inherited constructors.
int sink(int);
namespace n { struct X { int q; }; struct Y { int q; }; template <class T> struct Bx { T t; }; }
struct B {
    B(int) { sink(1); }
    B(n::X) { sink(1); }
    B(n::Y, short) { sink(1); }
    B(n::X*, n::X, n::X*) { sink(1); }
    B(B*, double) { sink(1); }
    B(n::X, n::Y) { sink(1); }
    B(const char*, const char*) { sink(1); }
    B(int*, char*, long&) { sink(1); }
    template <class T> B(T, T, int, int) { sink(1); }
    template <class T> B(T*, long, long, long, long) { sink(1); }
};
struct D : B { using B::B; int d = sink(1); };
template <class T> struct TB {
    TB(T) { sink(1); }
    TB(T*, int) { sink(1); }
    TB(TB<T>*) { sink(1); }
    TB(n::Bx<T>, int) { sink(1); }
    TB(n::Bx<n::Bx<T>>, char) { sink(1); }
    TB(T, T, T) { sink(1); }
    TB() {}
};
template <class T> struct TD : TB<T> { using TB<T>::TB; int d = sink(1); };
template <class T> struct TE : TB<int> { using TB<int>::TB; int d = sink(1); };
struct DD : D { using D::D; int e = sink(2); };
struct V : virtual B { using B::B; int d = sink(1); };
namespace n {
    struct Q : X { };
    struct NB { NB(X, int) { sink(1); } NB(NB*, X*) { sink(1); } };
    struct ND : NB { using NB::NB; int d = sink(1); };
}
int use() {
    n::X x; n::Y y; int i = 0; char c; long l;
    D a(1), b(x), b3(y, (short)1), e(&x, x, &x), f((B*)0, 1.0), g(x, y), h("a", "b"), j(&i, &c, l),
        k('c', 'd', 1, 1), m(&x, 1L, 1L, 1L, 1L);
    TD<n::X> t(x), u(&x, 1), v((TB<n::X>*)0), w(n::Bx<n::X>(), 1), z(n::Bx<n::Bx<n::X>>(), 'c'),
        z2(x, x, x);
    TD<int> q(1), r((TB<int>*)0); TE<char> te(1); DD dd(1); n::ND nd(x, 1), ne((n::NB*)0, &x);
    V vv(1); return 0;
}
// idle _ZN2TBIN1n1XEEC1Ev
// idle _ZN2TBIN1n1XEEC2Ev
// idle _ZN2TBIN1n1XEEC5Ev
// idle _ZN2TBIiEC1EN1n2BxINS2_IiEEEEc
// idle _ZN2TBIiEC1EN1n2BxIiEEi
// idle _ZN2TBIiEC1EPii
// idle _ZN2TBIiEC1Eiii
// idle _ZN2TBIiEC1Ev
// idle _ZN2TBIiEC2EN1n2BxINS2_IiEEEEc
// idle _ZN2TBIiEC2EN1n2BxIiEEi
// idle _ZN2TBIiEC2EPii
// idle _ZN2TBIiEC2Eiii
// idle _ZN2TBIiEC2Ev
// idle _ZN2TBIiEC5EN1n2BxINS2_IiEEEEc
// idle _ZN2TBIiEC5EN1n2BxIiEEi
// idle _ZN2TBIiEC5EPii
// idle _ZN2TBIiEC5Eiii
// idle _ZN2TBIiEC5Ev
// left _ZN1DCI11BEN1n1XENS1_1YE
// left _ZN1DCI11BEPKcS2_
// left _ZN1DCI11BEPN1n1XES2_S3_
// left _ZN1DCI11BEPS0_d
// left _ZN1DCI11BIcEET_S2_ii
// left _ZN1DCI21BEN1n1XENS1_1YE
// left _ZN1DCI21BEPKcS2_
// left _ZN1DCI21BEPN1n1XES2_S3_
// left _ZN1DCI21BEPS0_d
// left _ZN1DCI21BIcEET_S2_ii
// left _ZN1DCI51BEN1n1XENS1_1YE
// left _ZN1DCI51BEPKcS2_
// left _ZN1DCI51BEPN1n1XES2_S3_
// left _ZN1DCI51BEPS0_d
// left _ZN1DCI51BIcEET_S2_ii
// left _ZN1n2NDCI1NS_2NBEEPS1_PNS_1XE
// left _ZN1n2NDCI2NS_2NBEEPS1_PNS_1XE
// left _ZN1n2NDCI5NS_2NBEEPS1_PNS_1XE
// left _ZN2TDIN1n1XEECI12TBIS1_EENS0_2BxINS5_IS1_EEEEc
// left _ZN2TDIN1n1XEECI12TBIS1_EEPS4_
// left _ZN2TDIN1n1XEECI22TBIS1_EENS0_2BxINS5_IS1_EEEEc
// left _ZN2TDIN1n1XEECI22TBIS1_EEPS4_
// left _ZN2TDIN1n1XEECI52TBIS1_EENS0_2BxINS5_IS1_EEEEc
// left _ZN2TDIN1n1XEECI52TBIS1_EEPS4_
// left _ZN2TDIiECI12TBIiEEPS2_
// left _ZN2TDIiECI22TBIiEEPS2_
// left _ZN2TDIiECI52TBIiEEPS2_
