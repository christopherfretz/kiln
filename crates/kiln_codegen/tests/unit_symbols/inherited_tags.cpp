// Abi tags of inherited constructors.
#define TAG(x) __attribute__((abi_tag(x)))
int sink(int);
struct B { TAG("c") B(int) { sink(1); } TAG("m") B(int, char) { sink(1); }
    template <class T> TAG("mt") B(T*) { sink(1); } B(long, long) { sink(1); }
    template <class T> B(T*, long) { sink(1); } };
struct D : B { using B::B; int d = sink(1); };
struct E : D { using D::D; int e = sink(1); };
template <class T> struct TB { TAG("c") TB(T) { sink(1); } TB(T, int) { sink(1); }
    template <class U> TAG("u") TB(T, U*) { sink(1); } };
template <class T> struct TD : TB<T> { using TB<T>::TB; int d = sink(1); };
struct FromT : TB<int> { using TB<int>::TB; int d = sink(1); };
struct TAG("cl") TaggedB { TaggedB(int) { sink(1); } };
struct FromTagged : TaggedB { using TaggedB::TaggedB; int d = sink(1); };
struct TAG("cl") TaggedD : B { using B::B; int d = sink(1); };
void use() { int i; D a(1), b(1, 'c'), c(&i), d(1L, 1L), x(&i, 1L); E e(1), e2(1L, 1L);
    TD<int> t(1), u(1, 1), v(1, &i); TD<char> tc('c'); FromT f(1), g(1, 1), h(1, &i);
FromTagged ft(1); TaggedD td(1), tdd(1L, 1L); }
// idle _ZN10FromTagged{C1,C2,C5}EOS_ _ZN10FromTagged{C1,C2,C5}ERKS_ _ZN10FromTagged{D1,D2,D5}Ev
// idle _ZN1B{C1,C2,C5}EOS_ _ZN1B{C1,C2,C5}ERKS_ _ZN1B{D1,D2,D5}Ev _ZN1D{C1,C2,C5}EOS_
// idle _ZN1D{C1,C2,C5}ERKS_ _ZN1D{D1,D2,D5}Ev _ZN1E{C1,C2,C5}EOS_ _ZN1E{C1,C2,C5}ERKS_
// idle _ZN1E{D1,D2,D5}Ev _ZN2TBIcE{C1,C2,C5}EOS0_ _ZN2TBIcE{C1,C2,C5}ERKS0_
// idle _ZN2TBIcE{C1,C2,C5}Eci _ZN2TBIcE{D1,D2,D5}Ev _ZN2TBIiE{C1,C2,C5}EOS0_
// idle _ZN2TBIiE{C1,C2,C5}ERKS0_ _ZN2TBIiE{D1,D2,D5}Ev _ZN2TDIcE{C1,C2,C5}EOS0_
// idle _ZN2TDIcE{C1,C2,C5}ERKS0_ _ZN2TDIcE{D1,D2,D5}Ev _ZN2TDIiE{C1,C2,C5}EOS0_
// idle _ZN2TDIiE{C1,C2,C5}ERKS0_ _ZN2TDIiE{D1,D2,D5}Ev _ZN5FromT{C1,C2,C5}EOS_
// idle _ZN5FromT{C1,C2,C5}ERKS_ _ZN5FromT{D1,D2,D5}Ev _ZN7TaggedBB2cl{C1,C2,C5}EOS_
// idle _ZN7TaggedBB2cl{C1,C2,C5}ERKS_ _ZN7TaggedBB2cl{D1,D2,D5}Ev _ZN7TaggedDB2cl{C1,C2,C5}EOS_
// idle _ZN7TaggedDB2cl{C1,C2,C5}ERKS_ _ZN7TaggedDB2cl{D1,D2,D5}Ev
// left _ZN10FromTaggedCI17TaggedBB2clEi
// left _ZN10FromTaggedCI27TaggedBB2clEi
// left _ZN10FromTaggedCI57TaggedBB2clEi
// left _ZN1BC1B2mtIiEEPT_
// left _ZN1BC2B2mtIiEEPT_
// left _ZN1BC5B2mtIiEEPT_
// left _ZN1DCI11BEi
// left _ZN1DCI11BEic
// left _ZN1DCI11BIiEEPT_
// left _ZN1DCI21BEi
// left _ZN1DCI21BEic
// left _ZN1DCI21BIiEEPT_
// left _ZN1DCI51BEi
// left _ZN1DCI51BEic
// left _ZN1DCI51BIiEEPT_
// left _ZN1ECI11BEi
// left _ZN1ECI21BEi
// left _ZN1ECI51BEi
// left _ZN2TBIcEC1B1cEc
// left _ZN2TBIcEC2B1cEc
// left _ZN2TBIcEC5B1cEc
// left _ZN2TBIiEC1B1cEi
// left _ZN2TBIiEC1B1uIiEEiPT_
// left _ZN2TBIiEC2B1cEi
// left _ZN2TBIiEC2B1uIiEEiPT_
// left _ZN2TBIiEC5B1cEi
// left _ZN2TBIiEC5B1uIiEEiPT_
// left _ZN2TDIcECI12TBIcEEc
// left _ZN2TDIcECI22TBIcEEc
// left _ZN2TDIcECI52TBIcEEc
// left _ZN2TDIiECI12TBIiEEi
// left _ZN2TDIiECI12TBIiEIiEEiPT_
// left _ZN2TDIiECI22TBIiEEi
// left _ZN2TDIiECI22TBIiEIiEEiPT_
// left _ZN2TDIiECI52TBIiEEi
// left _ZN2TDIiECI52TBIiEIiEEiPT_
// left _ZN5FromTCI12TBIiEEi
// left _ZN5FromTCI12TBIiEIiEEiPT_
// left _ZN5FromTCI22TBIiEEi
// left _ZN5FromTCI22TBIiEIiEEiPT_
// left _ZN5FromTCI52TBIiEEi
// left _ZN5FromTCI52TBIiEIiEEiPT_
// left _ZN7TaggedDB2clCI11BEi
// left _ZN7TaggedDB2clCI11BEll
// left _ZN7TaggedDB2clCI21BEi
// left _ZN7TaggedDB2clCI21BEll
// left _ZN7TaggedDB2clCI51BEi
// left _ZN7TaggedDB2clCI51BEll
