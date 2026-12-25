// [expr.prim.req.general]/3, [expr.prim.req.nested]: a nested requirement that
// names no parameter, in an alias template's requires-expression that has a
// parameter list, is part of the mangled name of a function template on the
// alias: two requirements that are not satisfied do not share a name
// (WP-6495). The names are those of clang 19 and 22.
//@ expect: run
//@ std: c++20
//@ stdout: 123
extern "C" int printf(const char *, ...);
template <bool V> struct B {};
template <class U> using A = B<requires(U u) { requires sizeof(short) == 2; }>;
template <class U> using C = B<requires(U u) { requires sizeof(short) == 8; }>;
template <class U> using D = B<requires(U u) { requires sizeof(short) == 9; }>;
template <class U> int g(U, A<U> *) { return 1; }
template <class U> int g(U, C<U> *) { return 2; }
template <class U> int h(U, D<U> *) { return 3; }
// Two functions, not a redefinition.
template <class U> int k(U, C<U> *) { return 4; }
template <class U> int k(U, D<U> *) { return 5; }
int n1() __asm__("_Z1gIiEiT_P1BIXrQS0__QeqLm2ELi2EEEE");
int n2() __asm__("_Z1gIiEiT_P1BIXrQS0__QeqLm2ELi8EEEE");
int n3() __asm__("_Z1hIiEiT_P1BIXrQS0__QeqLm2ELi9EEEE");
int main() {
  printf("%d%d%d\n", g(1, (B<true> *)0), g(1, (B<false> *)0), h(1, (B<false> *)0));
  int (*volatile p[])() = {n1, n2, n3};
}
