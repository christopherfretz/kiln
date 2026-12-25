// [temp.dep.type]/5.4: `A` and `M::Q`, found nowhere at the definition in a precompiled
// header, are looked up in the class that the consumer's instantiation has (WP-5817).
//@ expect: run
//@ pch: Inputs/member-qualifier-dependent-base.h
//@ stdout: 50 50 50 50 50 50 50 50
extern "C" int printf(const char *, ...);
struct X : B2 { using A = B2; struct M { using Q = B2; }; };
int main() {
  C<X> c;
  P<X *> p;
  printf("%d %d %d %d %d %d %d %d\n", c.f(), c.g(&c), c.data(), c.id(), c.arrow(c), c.dmi, p.f(), object(c));
}
