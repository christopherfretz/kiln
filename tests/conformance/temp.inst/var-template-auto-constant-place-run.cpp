//@ expect: run
//@ std: c++20
//@ stdout: 1 2 3 4 5 main
// WP-6004: a variable template specialization declared `const auto` that only
// the body of a template names is instantiated where that body stands, also in
// a template that is never instantiated, so before a variable named later. One
// that an instantiation at the end of the translation unit needs comes after
// what was instantiated there before it.
extern "C" int printf(const char *, ...);
int e(int i) { return printf("%d ", i), i; }
template <int I> auto plain = e(I);
template <int I> const auto constant = e(I);
template <class T> const auto late = e(sizeof(T));
template <class T> int never() { return constant<1>; }
template <class T> struct Never { int member() { return constant<2>; } };
template <class T> int instantiated() { return late<T>; }
int use() { return constant<3> + plain<4> + instantiated<char[5]>(); }
int main() { printf("main\n"); }
