// [expr.prim.req.general]/5, [temp.deduct.general]/8: whether a requirement
// holds in one specialization does not depend on the specializations made
// before it. For `T = A` the list `{{{k}}}` has no scalar in braces and the
// requirement holds; for `T = int` it has one pair too many, checked for the
// first time when `int` is substituted, and the requirement is false
// (WP-6441). `-order-first-run.cpp` makes the specialization for `A` first.
//@ expect: run
//@ std: c++20
//@ args: -Wno-many-braces-around-scalar-init
//@ stdout: 1 2
extern "C" int printf(const char *, ...);
struct A { A() {} A(const A &) {} };
template <class X> struct R { const X &r; };
template <class T> int f(T t) {
  return [&](auto u) {
    T k = t;
    return requires { R<T>{{{k}}}; sizeof(u); } ? 1 : 2;
  }(1);
}
#ifdef FIRST
int first() { return f(A()); }
#else
int first() { return 1; }
#endif
int main() {
  int a = first();
  printf("%d %d\n", a, f(1));
}
