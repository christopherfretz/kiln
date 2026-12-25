// The program of call-candidates-repeat.cpp at level 19 (spec/ast.md
// §18.13.11, WP-5763): both resolutions of the macro's operator, and both
// specializations of `minus`, have the function of `acme` among their
// candidates and select it.
//@ std: c++20
//@ requires: clang<22
//@ written-refs: call-candidates-repeat-compat19.refs
namespace acme { struct Q {}; }
template <class T> struct Sink {};
template <class T> struct Z {
  friend auto h(Z *) { return acme::Q{}; }
  friend auto h(Z *, int) { return acme::Q{}; }
};
auto h(Z<int> *);
auto h(Z<int> *, int);
template struct Z<int>;
namespace acme { int operator+(Sink<int>, Q (*)(Z<int> *)); }
template <class T, class F = decltype(h((Z<T> *)0))>
typename F::none operator+(Sink<T>, acme::Q (*)(Z<int> *));
template <class T> int operator+(Sink<T>, acme::Q (*)(Z<int> *));

// The argument of a macro, expanded twice.
#define TWICE(x) (x) * (x)
int a = TWICE(Sink<int>{} + &h);

// One place of a template, per instantiation.
template <class T> struct Y {
  friend auto g(Y *) { return acme::Q{}; }
  friend auto g(Y *, int) { return acme::Q{}; }
};
auto g(Y<int> *);
auto g(Y<int> *, int);
template struct Y<int>;
namespace acme {
int operator-(Sink<int>, Q (*)(Y<int> *));
int operator-(Sink<long>, Q (*)(Y<int> *));
} // namespace acme
template <class T, class F = decltype(g((Y<T> *)0))>
typename F::none operator-(Sink<T>, acme::Q (*)(Y<int> *));
template <class T> int operator-(Sink<T>, acme::Q (*)(Y<int> *));
template <class T> int minus() { return Sink<T>{} - &g; }
int b = minus<int>();
int c = minus<long>();
