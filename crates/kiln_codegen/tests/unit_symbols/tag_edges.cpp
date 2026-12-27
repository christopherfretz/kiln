// Abi tags in unusual places.
#define TAG(...) __attribute__((abi_tag(__VA_ARGS__)))
struct TAG("t") T { int v; };
struct Base { typedef T type; T made() { return T(); } };
struct D : Base { type x; type m(int) { return T(); } using Al = T; Al a(Al) { return T(); } };
T dflt(int, int = sizeof(T)) { return T(); }
namespace a { inline namespace TAG("i") b { struct S { int v; }; int f(int) { return 1; } int v = 1; template <class X> int t(X) { return 1; } enum E { e }; } }
int en(a::E) { return 1; }  a::E er(int) { return a::e; }  a::S sr(int) { return a::S(); }
TAG("f") int tagged(T) { return 1; }  TAG("a", "b") int two(int) { return 1; } TAG("t") T same(int) { return T(); }
TAG("t") int with_same(T) { return 1; }
typedef _Complex double Cd; int cplx(Cd) { return 1; }
typedef int V4 __attribute__((vector_size(16))); int vec(V4) { return 1; }
template <class X> struct Bx { int g(X) { return 1; } T h(X) { return T(); } static T s; };
template <class X> T Bx<X>::s;
struct TAG("o") Outer { struct In { int g(T) { return 1; } }; In i(int) { return In(); } static int s; };
int Outer::s = 1; Outer::In oi(int) { return Outer::In(); } int op(Outer::In) { return 1; }
T* ptr; T (*fp)(int); T T::*mp; const T ct = {1}; T* const cpt = nullptr;
extern "C" T cret(int) { return T(); }
extern "C" T cvar; T cvar;
template <class X> X conv(X) { return X(); }
struct Cv { operator T*() { return nullptr; } operator T&() { return *ptr; } template <class X> operator Bx<X>() { return Bx<X>(); } };
auto lam(T) { return 1; }
decltype(auto) dl(int) { return T(); }
auto au(int) { return T(); }
struct Fr { friend T fr(Fr) { return T(); } TAG("q") friend int fq(Fr) { return 1; } static T* sp; static T arr[2]; };
T* Fr::sp; T Fr::arr[2];
const void* use() {
  T t{}; D d; d.made(); d.m(1); d.a(t); Bx<int> b; b.g(1); b.h(1); Bx<T> c; c.g(t); c.h(t); Outer o; o.i(1).g(t); fr(Fr()); fq(Fr()); conv(t); conv(a::S());
  Cv cv; (T*)cv; (T&)cv; (Bx<int>)cv; a::t(1); a::t(a::S()); static const void* v[] = {&Bx<int>::s, &ct, &cpt}; return v; }
// idle _ZN1D{C1,C2,C5,D1,D2,D5}Ev _ZN1TB1t{C1,C2,C5}EOS_ _ZN1TB1t{C1,C2,C5}ERKS_
// idle _ZN1TB1t{C1,C2,C5,D1,D2,D5}Ev _ZN1a1b1S{C1,C2,C5}Ev _ZN2BxI1TB1tE{C1,C2,C5,D1,D2,D5}Ev
// idle _ZN2BxI1TB1tE1sE _ZN2BxIiE{C1,C2,C5}EOS0_ _ZN2BxIiE{C1,C2,C5}ERKS0_
// idle _ZN2BxIiE{C1,C2,C5,D1,D2,D5}Ev _ZN2Cv{C1,C2,C5,D1,D2,D5}Ev _ZN2Fr{C1,C2,C5}Ev
// idle _ZN4Base{C1,C2,C5,D1,D2,D5}Ev _ZN5OuterB1o{C1,C2,C5,D1,D2,D5}Ev
// idle _ZN5OuterB1o2In{C1,C2,C5}Ev
// left _Z3vecDv4_i
// left _Z4cplxCd
// left _ZL2ct
// left _ZL3cpt
