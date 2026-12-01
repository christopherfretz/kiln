// [dcl.fct.default]/4 valid twin of
// friend-default-arg-redeclared-recovery.cpp: a friend with a default
// argument that is its function's only declaration, in a class defined
// in extern "C", is found by argument-dependent lookup and called with
// and without the argument, in a statement and in an operand.
//@ expect: run
//@ stdout: 7
extern "C" int printf(const char *, ...);
namespace a {
extern "C" {
struct S {
  int m;
  friend int cf(S s, int k = 4) { return s.m + k; }
};
}
}
int r;
void w() { cf(a::S{1}); }
int main() {
  w();
  r = cf(a::S{2}) + cf(a::S{0}, 1);
  printf("%d\n", r);
  return r == 7 ? 0 : 1;
}
