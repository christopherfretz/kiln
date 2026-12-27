// Abi tags that only a value argument brings into a name.
#define TAG(x) __attribute__((abi_tag(x)))
struct TAG("t") X { int m; static int s; enum E { e }; int f(); static int sf(); };
int X::s; int X::f() { return 1; } int X::sf() { return 1; }
namespace n { inline namespace TAG("nt") v { int e; int fn() { return 1; } } }
template <class T> TAG("vt") int V = 1;
template <class T> struct Vs { TAG("mt") static int v; }; template <class T> int Vs<T>::v = 1;
TAG("own") int tagged; TAG("fown") int tagged_fn() { return 1; }
template <X* P> struct HP {}; template <int* P> struct HI {}; template <int X::* P> struct HM {};
template <void (X::*P)()> struct HF {}; template <X::E E> struct HE {};
template <int (*P)()> struct HFn {};
template <int& R> struct HR {}; template <X** P> struct HPP {}; template <auto A> struct HA {};
template <class T, T* P> struct HT {}; template <HP<nullptr>* P> struct HN {};
template <class... T> struct Pk {}; template <int*... P> struct HPk {};
template <int* P> using Al = HI<P>; template <class T> using Id = T;
HP<nullptr> r1() { return {}; } HI<&X::s> r2() { return {}; } HM<&X::m> r3() { return {}; }
HF<nullptr> r4() { return {}; }
HE<X::e> r5() { return {}; } HFn<&X::sf> r6() { return {}; } HR<X::s> r7() { return {}; }
HPP<nullptr> r8() { return {}; }
HA<&X::s> r9() { return {}; } HT<X, nullptr> r10() { return {}; } HN<nullptr> r11() { return {}; }
Pk<int, HP<nullptr>> r12() { return {}; } HPk<&X::s, nullptr> r13() { return {}; }
Al<&X::s> r14() { return {}; }
Id<HP<nullptr>>* r15() { return nullptr; } HI<&n::e> r16() { return {}; }
HFn<&n::fn> r17() { return {}; }
HI<&tagged> r18() { return {}; } HFn<&tagged_fn> r19() { return {}; }
HI<&V<int>> r20() { return {}; }
HI<&V<X>> r21() { return {}; } HI<&Vs<int>::v> r22() { return {}; }
HM<nullptr> r23() { return {}; }
int (*r24())(HP<nullptr>) { return nullptr; } HP<nullptr> X::* r25() { return nullptr; }
HP<nullptr> v1; HI<&X::s> v2; HM<&X::m> v3; HE<X::e> v4; HFn<&X::sf> v5; HI<&V<int>> v6;
HI<&n::e> v7; HI<&tagged> v8;
HP<nullptr>* v9; HA<&X::m> v10; HM<nullptr> v11; HPk<&X::s> v12;
namespace n { HP<nullptr> r1() { return {}; } HI<&X::s> v2;
    struct C { HP<nullptr> m() { return {}; } static HP<nullptr> s; }; HP<nullptr> C::s; }
inline int sl() { static HP<nullptr> a; static HI<&X::s> b; static HE<X::e> c;
    return sizeof(a) + sizeof(b) + sizeof(c); }
void p1(HP<nullptr>) {} void p2(HI<&X::s>) {} void p3(HM<&X::m>) {} void p4(HE<X::e>) {}
void p5(HI<&tagged>) {}
template <class T> HP<nullptr> t1(T) { return {}; } template <class T> void t2(T) {}
void use() { n::r1(); n::C().m(); sl(); t1(1); t2(HP<nullptr>()); t2(HI<&X::s>());
    t2(HI<&V<int>>()); Vs<int>::v++; }
