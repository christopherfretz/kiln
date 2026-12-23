#include <cstdio>
namespace legacy { struct Base { template<class U> int o(U*) { return 1; } int o(int) { return 1; } }; using AL = Base; namespace In { using IB = Base; } }
struct OB { template<class U> int o(U*) { return 2; } int o(int) { return 2; } };
struct None {}; struct Hides : OB { typedef OB AL; struct In { typedef OB IB; }; };
namespace legacy {
template <class T> struct P : T, Base { int g(T *t) { return this->AL::o(t); } friend int fr(P *c, T *t) { return c->AL::o(t); } };
template <class T, class U> struct S;
template <class T> struct S<T, int> : T, Base { int g(T *t) { return this->AL::o(t); } friend int frs(S *c, T *t) { return c->AL::o(t); } };
template <class X> struct Out { template <class T> struct M : T, Base { int g(T *t) { return this->AL::o(t); } friend int frm(M *c, T *t) { return c->AL::o(t); } }; };
template <class T> int loc() { struct L : T, Base { } l; T t; return l.AL::o(&t); }
}
template <class T> void row(const char *n) { T t; legacy::P<T> p; legacy::S<T, int> s; typename legacy::Out<int>::template M<T> m;
  std::printf("%s this=%d friend=%d partial=%d fpartial=%d mct=%d fmct=%d l.=%d", n, p.g(&t), fr(&p,&t), s.g(&t), frs(&s,&t), m.g(&t), frm(&m,&t), legacy::loc<T>());
   std::printf("\n"); }
int main() { row<None>("none "); row<Hides>("hides"); }
