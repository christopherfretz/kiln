// [temp.dep.type]/1, /5.4: a base that is the current instantiation (`struct L : C` in
// `C`) and has a dependent base itself: `A` of `this->A::m()` is found in the
// instantiation (WP-5817), as clang 19 and 22 and g++ 16.1 say; g++ 13 and 14 reject it.
//@ expect: run
//@ stdout: 50 50 50
extern "C" int printf(const char *, ...);
struct B2 { int m() { return 50; } };
struct X : B2 { using A = B2; };
template <class T> struct C : T {
  struct H;
  int f() {
    struct L : C { int g() { return this->A::m(); } } l;
    return l.g();
  }
  int g() {
    struct K : C<T> { int g() { return this->A::m(); } } k;
    return k.g();
  }
};
template <class T> struct C<T>::H : C { int g() { return this->A::m(); } };
int main() { printf("%d %d %d\n", C<X>().f(), C<X>().g(), C<X>::H().g()); }
