// [temp.friend]/1.2 (WP-5992): qualified friends that name a specialization
// of a function template by deduction, read from a module: they
// give access in the consumer, for a class, for the specializations of a
// class template instantiated there and for those the consumer
// instantiates.
//@ expect: run
//@ std: c++20
//@ module: qfds=Inputs/qualified-friend-deduced-specialization.cppm
//@ stdout: 1 2 3 3 8
//@ stdout: 1 2 3 3 8
import qfds;
extern "C" int printf(const char *, ...);
int main() {
  S s;
  D<int> d;
  E<int> e;
  E<long> el;
  A a;
  C c;
  printf("%d %d %d %d %d\n", acme::f(s), acme::f(d), acme::f(e), acme::f(el), acme::nondep(a));
  printf("%d %d %d %d %d\n", c.k(s), c.k(d), c.k(e), c.k(el), c.nondep(a));
}
