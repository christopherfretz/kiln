struct B { int v; ~B() {} };
namespace N { struct Q { ~Q() {} }; template <class U> struct X { ~X() {} }; }
template <class U> using Alias = B;
typedef int I;
template <class T> int f1(T *p) { return (p->B::~B(), 7); }
template <class T> int f2(T *p) { return (p->T::~T(), 7); }
template <class T> int f3(T *p) { return (p->N::Q::~Q(), 7); }
template <class T> int f4(T *p) { return (p->::N::Q::~Q(), 7); }
template <class T> int f5(T *p) { return (p->Alias<T>::~B(), 7); }
template <class T> int f6(T *p) { return (p->template Alias<T>::~B(), 7); }
template <class T> int f7(T &p) { return (p.B::~B(), 7); }
template <class T> struct D1 : B { int f() { return (this->B::~B(), 7); } };
template <class T> struct D2 : T { int f() { return (this->B::~B(), 7); } };
template <class T, class P> void f8(P *p) { p->N::X<T>::~X<T>(); }
template <class T> void f9(T *p) { p->decltype(B())::~B(); }
template <class T> void f10(T *p) { p->B::~decltype(*p)(); }
template <class T> void f11(T *p) { p->I::~I(), p->I::~I(); }
template <class T> void f12(T x) { auto l = [](auto *p) { using J = T; p->J::~J(); }; l(&x); }
template <class T> void f13(T x) { auto l = [](auto *p) { using J = T; auto m = [](auto *q) { q->J::~J(); }; m(p); }; l(&x); }
template <class T> struct M { template <class U> void m(U *p) { using J = T; p->J::~J(); } };
template <class T> void f14(T *p) { p->~T(); }
template <class T> void f15(T *p) { static_assert(requires { p->B::~B(); }); }
inline void f16(int *p) { p->I::~I(); }
inline void f17(int *p) { f2(p); f11(p); f12(*p); M<int>().m(p); }
