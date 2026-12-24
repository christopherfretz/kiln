// [temp.over.link]/6: templates a module interface declares with a constant
// concept argument are defined by the same heads in its implementation unit
// (WP-6030).
//@ expect: run
//@ std: c++20
//@ module: cca=Inputs/constant-concept-argument.cppm
//@ unit: Inputs/constant-concept-argument-impl.cpp
//@ stdout: 1 2 3 5 6 7 8
import cca;
extern "C" int printf(const char *, ...);
int main() {
  C<int> c;
  printf("%d %d %d %d %d %d %d\n", f(0), g(0), h(0), c.m(), c.n('a'), w<1>(), q(0));
}
