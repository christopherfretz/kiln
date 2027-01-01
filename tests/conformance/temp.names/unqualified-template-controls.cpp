// [namespace.udir], [basic.lookup.unqual], [temp.local] Lookup paths
// to one declaration and names hidden in a nearer scope.
//@ expect: compile-ok
//@ args: -std=gnu++23

template<template<class> class C> struct Use {};
namespace lib {
  inline namespace version { template<class> struct Box {}; }
}
namespace left { using namespace lib; }
namespace right { using namespace lib; }
namespace same {
  using lib::Box;
  using namespace lib;
  struct D : Box<int> {};
  Use<Box> u;
}
namespace paths {
  using namespace left;
  using namespace right;
  using namespace lib::version;
  struct D : Box<int> {};
  Use<Box> u;
}

namespace acme { template<class> struct Box {}; }
template<class T> struct Box {
  using Self = Box<T>;
  Use<Box> u;
};
using namespace acme;
struct Derived : ::Box<int> {
  Derived() : Box<int>() {}
  using Another = Box<long>;
};
template<template<class> class Box> struct Param : Box<int> { Use<Box> u; };
void local() {
  struct Box {};
  struct D : Box {};
  struct Box b;
}

namespace args { struct X {}; template<class T> void call(X); }
void adl() { call<int>(args::X{}); }
struct stat {};
int stat(int);
struct stat s;
struct item {};
int item;
struct item t;
