// [basic.lookup.qual.general]/2-3, [temp.dep.type]/1, /5.2: the first name of
// a member access's qualifier is looked up in the class of the instantiation
// when the object's type is dependent and is not the current instantiation:
// another specialization of the enclosing template, a use outside the class,
// a type deduced from an initializer. The controls of WP-5595, which keeps
// the definition's answer only for the current instantiation. clang 19 and
// 22 give 2 for all; g++ 14 and 16.1 look nothing up again (1).
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: 2 2 2 2 2 2 2
extern "C" int printf(const char *, ...);
struct Base { int m() { return 1; } };
struct OB { int m() { return 2; } };
using AL = Base;
struct Val : Base, OB { using AL = OB; };
template <class T> struct C : T {
  int other(C<T *> *p) { return p->AL::m(); }
  template <class U> int same_argument(C<U> *p) { return p->AL::m(); }
  int deduced() { auto *w = this; return w->AL::m(); }
};
template <class T> struct C<T *> : T {
  int other(C<T> *p) { return p->AL::m(); }
  int deduced() { auto &w = *this; return w.AL::m(); }
};
template <class T> int function(C<T> *p) { return p->AL::m(); }
template <class T> int function_partial(C<T *> *p) { return p->AL::m(); }
int main() {
  C<Val> c;
  C<Val *> p;
  printf("%d %d %d %d %d %d %d\n", c.other(&p), p.other(&c), c.same_argument(&c), c.deduced(),
         p.deduced(), function(&c), function_partial(&p));
}
