// [basic.lookup.qual.general]/2: names inside the template-argument list of a
// member-access qualifier (`d->X<In::Tg>::k()` and
// `d->template X<In::Tg>::k()`) are looked up in the enclosing context, not
// in the object's class (WP-5523).
//@ expect: run
//@ std: c++20

struct Tag { static const int v = 1; };
template<class U> struct X { int k() { return U::v; } };
struct T2 { static const int v = 2; };
namespace In { using Tg = Tag; }
struct D : X<Tag>, X<T2> { struct In { using Tg = T2; }; };
int f(D* d) { return d->X<In::Tg>::k(); }
template<class T> int g(T* d) { return d->template X<In::Tg>::k(); }
int main() {
  D d;
  return (f(&d) == 1 && g(&d) == 1) ? 0 : 1;
}
