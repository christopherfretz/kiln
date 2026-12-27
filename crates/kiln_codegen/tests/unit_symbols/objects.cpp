// Template arguments of floating-point and class type.
int sink(int);
struct P { int a; int b; constexpr P(int a, int b) : a(a), b(b) {} };
struct Q { P p; const char* s; int* q; };
struct Em {};
struct Fl { float f; double d; bool b; };
struct Ar { int v[3]; };
union Un { int i; float f; };
enum class E { a, b };
struct WE { E e; P* pp; int P::*m; };
P gp(1, 2);
template <P X> int obj() { return X.a; }
template <Q X> int obj2() { return X.p.a; }
template <Em X> int obj3() { return 1; }
template <Fl X> int obj4() { return X.b; }
template <Ar X> int obj5() { return X.v[0]; }
template <Un X> int obj6() { return X.i; }
template <WE X> int obj7() { return int(X.e); }
template <double D> int dbl() { return D > 1; }
template <float D> int flt() { return D > 1; }
template <long double D> int ldbl() { return D > 1; }
template <int* P> int off() { return 1; }
int arr[4];
extern int gx;
template <P X> struct Obj { int f() { return X.a; } };
template <P X> int par(Obj<X>) { return X.b; }
int use() {
    return obj<P(1, 2)>() + obj<P(0, 0)>() + obj<P(3, 0)>() + obj<P(0,3)>() + obj2<Q{P(1, 2),
        nullptr, &gx}
    >() + obj2<Q{P(0, 0), nullptr, nullptr} >() + obj3<Em{} >() + obj4<Fl{1.5f, 2.5, true}
    >() + obj4<Fl{0, 0, false} >() + obj5<Ar{1, 2, 3} >() + obj5<Ar{1} >() + obj5<Ar{}
    >() + obj6<Un{1} >() + obj6<Un{.f = 1} >() + obj6<Un{0} >() + obj7<WE{E::b, &gp, &P::b}
    >() + obj7<WE{}
    >() + dbl<1.5>() + dbl<0.0>() + dbl<-0.0>() + flt<1.5f>() + ldbl<2.0L>() + off<&arr[1]>() +
        off<arr>() + Obj<P(4, 5)>().f() + par(Obj<P(4, 5)>());
}
// idle _Z4sinki _ZN1P{C1,C2,C5}EOS_ _ZN1P{C1,C2,C5}ERKS_ _ZN1P{C1,C2,C5}Eii _ZN1P{D1,D2,D5}Ev gx
// left _Z3objIXtl1PEEEiv
// left _Z3objIXtl1PLi0ELi3EEEEiv
// left _Z3objIXtl1PLi1ELi2EEEEiv
// left _Z3objIXtl1PLi3EEEEiv
// left _Z3offIXadL_Z3arrEEEiv
// left _Z3offIXadixL_Z3arrELl1EEEiv
// left _Z3parIXtl1PLi4ELi5EEEEi3ObjIXT_EE
// left _Z4ldblILe00000000000040008000000000000000EEiv
// left _Z4obj2IXtl1QEEEiv
// left _Z4obj2IXtl1Qtl1PLi1ELi2EELPKc0EadL_Z2gxEEEEiv
// left _Z4obj3IXtl2EmEEEiv
// left _Z4obj4IXtl2FlEEEiv
// left _Z4obj4IXtl2FlLf3fc00000ELd4004000000000000ELb1EEEEiv
// left _Z4obj5IXtl2ArEEEiv
// left _Z4obj5IXtl2ArtlA3_iLi1EEEEEiv
// left _Z4obj5IXtl2ArtlA3_iLi1ELi2ELi3EEEEEiv
// left _Z4obj6IXtl2UnEEEiv
// left _Z4obj6IXtl2Undi1fLf3f800000EEEEiv
// left _Z4obj6IXtl2Undi1iLi1EEEEiv
// left _Z4obj7IXtl2WEEEEiv
// left _Z4obj7IXtl2WEL1E1EadL_Z2gpEadL_ZN1P1bEEEEEiv
// left _ZN3ObjIXtl1PLi4ELi5EEEE1fEv
