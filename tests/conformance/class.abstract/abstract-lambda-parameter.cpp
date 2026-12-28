// [class.abstract]/3, [expr.prim.lambda.closure]: a parameter of a lambda's
// call operator may not be of an abstract class, as of any function that is
// defined; an instantiated one is reported in the instantiation. kiln accepted
// it (WP-5869).
//@ std: c++20
//@ expect: compile-fail
//@ diag: 23:17 error "parameter type 'A' is an abstract class"
//@ diag: 18:16 note "unimplemented pure virtual method 'f' in 'A'"
//@ diag: 24:19 error "parameter type 'A' is an abstract class"
//@ diag: 25:23 error "parameter type 'const A' is an abstract class"
//@ diag: 26:26 error "parameter type 'Lazy<int>' is an abstract class"
//@ diag: 21:16 note "unimplemented pure virtual method 'f' in 'Lazy'"
//@ diag: 27:27 error "parameter type 'A' is an abstract class"
//@ diag: 28:54 error "parameter type 'A' is an abstract class"
//@ diag: 29 error "parameter type 'A' is an abstract class"
//@ diag: 30:15 note "in instantiation of function template specialization 'dependent<A>' requested here"
struct A {
  virtual void f() = 0;
};
template <class T> struct Lazy {
  virtual void f() = 0;
};
auto named = [](A a) {};
auto unnamed = [](A) {};
auto second = [](int, const A) {};
auto specialization = [](Lazy<int> a) {};
auto generic = [](auto a, A b) {};
template <class T> void nondependent() { auto l = [](A a) {}; }
template <class T> void dependent() { auto l = [](T a) {}; }
template void dependent<A>();
auto reference = [](A &, const A &, A *, Lazy<char> *) {};
auto generic_ok = [](auto a) {};
