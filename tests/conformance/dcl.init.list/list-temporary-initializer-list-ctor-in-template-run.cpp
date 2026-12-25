// [over.match.list]/1, [dcl.init.list]/3: `Y{1}` converts 1 to the element
// of an `initializer_list<Y>` and calls the constructor taking it ("int
// list"), in a template as outside one. clang 19 does so only outside: in an
// instantiation only `Y(int)` runs ("int"; WP-5987,
// docs/status/deviations.md). clang 22 and GCC agree with kiln.
//@ expect: run
//@ strict-diags
//@ std: c++20
//@ oracle: gcc
//@ skip(clang): clang 19 does not call the list constructor in a template
//@ stdout: outside: int list
//@ stdout: call: int list
//@ stdout: member: int list
//@ stdout: argument: int list
//@ stdout: variable: int list
//@ stdout: return: int list
//@ stdout: mem-init: int list
#include <initializer_list>
extern "C" int printf(const char*, ...);
struct Y {
  Y() {}
  Y(int) { printf(" int"); }
  Y(const Y&) {}
  Y(std::initializer_list<Y>) { printf(" list"); }
};
struct O { template <class T> void m(const Y&) {} };
template <class T> struct C {
  C(const Y&) {}
};
template <class T> struct M {
  C<T> c;
  M() : c{Y{1}} {}
};
template <class A, class B> struct Id { using type = B; };
template <class T, class D> void f(const D&) {}
template <class T> C<T> ret() { return Y{1}; }
template <class T> void g(T) {
  printf("call:");
  f<T>(Y{1});
  printf("\nmember:");
  O().template m<T>(Y{1});
  printf("\nargument:");
  C<T> c(Y{1});
  printf("\nvariable:");
  typename Id<T, Y>::type v = Y{1};
  printf("\nreturn:");
  ret<T>();
  printf("\nmem-init:");
  M<T> m;
  printf("\n");
}
int main() {
  printf("outside:");
  f<int>(Y{1});
  printf("\n");
  g(0);
}
