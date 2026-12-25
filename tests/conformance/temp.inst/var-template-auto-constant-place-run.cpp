//@ expect: run
//@ std: c++20
//@ stdout: 1 2 3 main
// WP-6004: a variable template specialization declared `const auto` that only
// the body of a template names is instantiated where that body stands, also in
// a template that is never instantiated, so before a variable named later.
extern "C" int printf(const char *, ...);
int e(int i) { return printf("%d ", i), i; }
template <int I> auto plain = e(I);
template <int I> const auto constant = e(I);
template <class T> int never() { return constant<1>; }
template <class T> struct Never { int member() { return constant<2>; } };
int use() { return plain<3>; }
int main() { printf("main\n"); }
