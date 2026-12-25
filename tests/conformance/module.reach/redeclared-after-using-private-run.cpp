// [module.reach]/3: a declaration that "does not appear within a
// private-module-fragment" is what an importer can reach, so a default argument
// or an array bound added there is not used by the importer, neither through a
// using-declaration nor through the name itself
// (private-fragment-default-argument-run.cpp): f(long), m(long) and own(int)
// are called and `a` keeps its unknown bound. clang 22 and 19 agree; GCC has no
// private module fragment (WP-5941).
//@ expect: run
//@ std: c++20
//@ module: redeclared_private=Inputs/redeclared-after-using-private.cppm
//@ stdout: through a using-declaration: 2 2 7 7 0
//@ stdout: in a template: 2 2 7 7 0
import redeclared_private;
extern "C" int printf(const char *, ...);
template <class T> int bound(T (&)[]) { return 0; }
template <class T, int N> int bound(T (&)[N]) { return N; }
template <class T> void in_template(T t) {
  printf("in a template: %d %d %d %d %d\n", q::f(0), D().m(t), q::own(0), D().own(0), bound(q::a));
}
int main() {
  printf("through a using-declaration: %d %d %d %d %d\n", q::f(0), D().m(0), q::own(0), D().own(0),
         bound(q::a));
  in_template(0);
}
