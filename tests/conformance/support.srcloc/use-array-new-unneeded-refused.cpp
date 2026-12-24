// [temp.inst]/3, [temp.inst]/12, docs/status/deviations.md (WP-6073): the
// lists have a value for each element, but kiln builds the initializer of an
// element that is left out, which instantiates the default member
// initializer of an aggregate and the default argument of a constructor
// template. clang and GCC accept this file.
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): clang accepts it
//@ diag: 13:47 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 17:61 error "type 'int' cannot be used prior to '::' because it has no members"
constexpr int line(int l = __builtin_LINE()) { return l; }
template <class T> struct Aggregate {
  int v; /* instantiated for `{}`: */ int w = T::nothing;
};
template <class T> struct Constructor {
  Constructor(int);
  template <class U = T> Constructor(U * = nullptr, int y = U::nothing);
  Constructor(char *);
};
struct A { Aggregate<int> *p = new Aggregate<int>[line() < 100 ? 2 : 2]{{1, 1}, {2, 2}}; };
struct B { Constructor<int> *p = new Constructor<int>[line() < 100 ? 2 : 2]{1, 2}; };
A a{};
B b{};
