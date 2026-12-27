// [over.ref]/1, [temp.dep.type]/5.2: `w->AL::m()` with a `w` of a specialization
// `Ptr<C>` is `w.operator->()->AL::m()`: the object expression is type-dependent
// and not known to be the current instantiation, so `AL` is looked up in the class
// the last `operator->` returns, also when that is the enclosing class (WP-5792).
// clang 19 and 22 give 2; g++ 13, 14 and 16.1 give 1, and so did kiln.
//@ expect: run
//@ stdout: 2
extern "C" int printf(const char *, ...);
struct Base { int m() { return 1; } };
struct OB { int m() { return 2; } };
using AL = Base;
struct Val : Base, OB { using AL = OB; };
template <class U> struct Ptr { U *p; U *operator->() { return p; } };
template <class T> struct C : T {
  int f() {
    Ptr<C> w{this};
    return w->AL::m();
  }
};
int main() {
  C<Val> x;
  printf("%d\n", x.f());
}
