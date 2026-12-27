// Inherited, defaulted and implicit members.
int sink(int);
struct N { N(); N(const N&); ~N(); N& operator=(const N&); };
struct B { B(int, int = 3) { sink(1); } B(const char*, ...) { sink(1); }
    template <class... T> B(T*...) { sink(1); } explicit B(long) noexcept { sink(1); }
protected: B(char) { sink(1); } };
struct V : virtual B { using B::B; V() : B(1) {} N n; };
struct W : V { using V::V; W() : B(1) {} N n; }; struct D : B { using B::B; N n; };
struct D2 : D { using D::D; N n; };
template <class T> struct TB { struct In { In(T) { sink(1); } }; TB(T, In) { sink(1); } };
template <class T> struct TD : TB<T> { using TB<T>::TB; N n; };
struct Din : TB<int>::In { using TB<int>::In::In; N n; };
namespace n { struct Bn { Bn(int) { sink(1); } }; }
namespace m { struct Dn : n::Bn { using n::Bn::Bn; N n; }; }
struct Cmp { int a; N n; bool operator==(const Cmp& o) const { return true; } };
struct Cm2 { Cmp c; bool operator==(const Cm2&) const = default; };
struct Vd { virtual ~Vd() = default; virtual int f() { return 1; } N n; };
struct Vd2 : Vd { int f() override { return 2; } }; struct Vv : virtual Vd { N k; };
struct Un { union { N n; int i; }; Un() : i(1) {} ~Un() {} }; struct Ar { N n[3]; };
struct Rf { N& r; N n; }; struct Mv { N n; Mv(Mv&&) = default; Mv() = default; };
struct Ex { N n; explicit operator bool() const { return true; } Ex() = default;
    Ex(const Ex&) = default; };
template <class T> struct Dt { Dt() = default; ~Dt() = default; Dt(const Dt&) = default; T t; };
template struct Dt<N>; extern template struct Dt<Ar>;
int use() { W w(1); V v(1); int i; D d(1), d3(1L); D2 e(1), e2(1L); TD<int> t(1, TB<int>::In(1));
    Din di(1); m::Dn dn(1); Cm2 c, c2(c); c2 = c; c == c2; Vd2 vv, vv2(vv); vv2 = vv; Vv q,
q2(q); q2 = q; delete new Vd2; delete new Vv; Un u; Ar a, a2(a); a2 = a; N nn; Rf r{nn}, r2(r);
Mv mv, mv2((Mv&&)mv); Dt<Ar> da, db(da); return 1; }
// idle _ZN1B{C1,C2,C5}EOS_ _ZN1B{C1,C2,C5}EPKcz _ZN1B{C1,C2,C5}ERKS_ _ZN1B{C1,C2,C5}Ec
// idle _ZN1B{D1,D2,D5}Ev _ZN1B{C1,C2,C5}IJEEEDpPT_ _ZN1BaSEOS_ _ZN1BaSERKS_ _ZN1D{C1,C2,C5}EOS_
// idle _ZN1D{C1,C2,C5}ERKS_ _ZN1D{C1,C2,C5}Ev _ZN1DaSEOS_ _ZN1DaSERKS_ _ZN1NC2ERKS_
// idle _ZN1N{C2,D2}Ev _ZN1V{C1,C2}EOS_ _ZN1V{C1,C2}ERKS_ _ZN1V{C1,C2}Ev _ZN1VaSEOS_ _ZN1VaSERKS_
// idle _ZN1W{C1,C2}EOS_ _ZN1W{C1,C2}ERKS_ _ZN1W{C1,C2,D2}Ev _ZN1WCI21BEii _ZN1WaSEOS_
// idle _ZN1WaSERKS_ _ZN1m2Dn{C1,C2,C5}EOS0_ _ZN1m2Dn{C1,C2,C5}ERKS0_ _ZN1m2DnaSEOS0_
// idle _ZN1m2DnaSERKS0_ _ZN1n2Bn{C1,C2,C5}EOS0_ _ZN1n2Bn{C1,C2,C5}ERKS0_ _ZN1n2Bn{D1,D2,D5}Ev
// idle _ZN1n2BnaSEOS0_ _ZN1n2BnaSERKS0_ _ZN2Ar{C1,C2,C5}EOS_ _ZN2AraSEOS_ _ZN2D2{C1,C2,C5}EOS_
// idle _ZN2D2{C1,C2,C5}ERKS_ _ZN2D2{C1,C2,C5}Ev _ZN2D2aSEOS_ _ZN2D2aSERKS_
// idle _ZN2DtI1NE{C1,C2,C5}ERKS1_ _ZN2DtI1NE{C1,C2,C5,D1,D2,D5}Ev _ZN2DtI1NEaSERKS1_
// idle _ZN2Ex{C1,C2,C5}ERKS_ _ZN2Ex{C1,C2,C5,D1,D2,D5}Ev _ZN2ExaSERKS_ _ZN2Rf{C1,C2,C5}EOS_
// idle _ZN2TBIiE{C1,C2,C5}EOS0_ _ZN2TBIiE{C1,C2,C5}ERKS0_ _ZN2TBIiE{D1,D2,D5}Ev
// idle _ZN2TBIiE2In{C1,C2,C5}EOS1_ _ZN2TBIiE2In{C1,C2,C5}ERKS1_ _ZN2TBIiE2In{D1,D2,D5}Ev
// idle _ZN2TBIiE2InaSEOS1_ _ZN2TBIiE2InaSERKS1_ _ZN2TBIiEaSEOS0_ _ZN2TBIiEaSERKS0_
// idle _ZN2TDIiE{C1,C2,C5}EOS0_ _ZN2TDIiE{C1,C2,C5}ERKS0_ _ZN2TDIiEaSEOS0_ _ZN2TDIiEaSERKS0_
// idle _ZN2UnUt_{C1,C2,C5}EOS0_ _ZN2UnUt_{C1,C2,C5}ERKS0_ _ZN2UnUt_{D1,D2,D5}Ev _ZN2UnUt_aSEOS0_
// idle _ZN2UnUt_aSERKS0_ _ZN2Vv{C1,C2}EOS_ _ZN2VvC2ERKS_ _ZN2Vv{C2,D2}Ev _ZN2VvaSEOS_
// idle _ZN3Cm2{C1,C2,C5}EOS_ _ZN3Cm2aSEOS_ _ZN3Cmp{C1,C2,C5}EOS_ _ZN3CmpaSEOS_
// idle _ZN3Din{C1,C2,C5}EOS_ _ZN3Din{C1,C2,C5}ERKS_ _ZN3DinaSEOS_ _ZN3DinaSERKS_
// idle _ZN3Vd2{C1,C2,C5}EOS_ _ZN3Vd2aSEOS_ _ZNK2ExcvbEv _ZdaPv _ZdaPvSt11align_val_t _ZdaPvm
// idle _ZdaPvmSt11align_val_t _ZdlPv _ZdlPvSt11align_val_t _ZdlPvmSt11align_val_t _Znam
// idle _ZnamSt11align_val_t _ZnwmSt11align_val_t
// left _ZN2TDIiECI12TBIiEEiNS2_2InE
// left _ZN2TDIiECI22TBIiEEiNS2_2InE
// left _ZN2TDIiECI52TBIiEEiNS2_2InE
