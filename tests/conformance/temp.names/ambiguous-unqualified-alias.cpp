// [class.base.init] The alias naming the base is not an injected class name.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=gnu++23
//@ diag: 40:14 error "reference to 'Box' is ambiguous"
//@ diag: 35:17 note "candidate found by name lookup is 'Box'"
//@ diag: 33:47 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 41:24 error "reference to 'Box' is ambiguous"
//@ diag: 35:17 note "candidate found by name lookup is 'Box'"
//@ diag: 33:47 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 42:7 error "reference to 'Box' is ambiguous" dup(clang)
//@ diag: 35:17 note "candidate found by name lookup is 'Box'"
//@ diag: 33:47 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 43:43 error "reference to 'Box' is ambiguous"
//@ diag: 35:17 note "candidate found by name lookup is 'Box'"
//@ diag: 33:47 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 44:38 error "reference to 'Box' is ambiguous"
//@ diag: 35:17 note "candidate found by name lookup is 'Box'"
//@ diag: 33:47 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 49:14 error "reference to 'Box' is ambiguous"
//@ diag: 35:17 note "candidate found by name lookup is 'Box'"
//@ diag: 33:47 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 50:24 error "reference to 'Box' is ambiguous"
//@ diag: 35:17 note "candidate found by name lookup is 'Box'"
//@ diag: 33:47 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 51:7 error "reference to 'Box' is ambiguous" dup(clang)
//@ diag: 35:17 note "candidate found by name lookup is 'Box'"
//@ diag: 33:47 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 52:43 error "reference to 'Box' is ambiguous"
//@ diag: 35:17 note "candidate found by name lookup is 'Box'"
//@ diag: 33:47 note "candidate found by name lookup is 'acme::Box'"

namespace acme { struct B {}; template<class> using Box = B; }
struct A {};
template<class> using Box = A;
template<template<class> class C> struct Use {};

namespace file {
  using namespace acme;
  struct D : Box<int> {};
  struct E : A { E() : Box<int>() {} };
  Use<Box> u;
  auto def = []<template<class> class C = Box>() {};
  template<template<class> class C = Box> struct Default {};
}

void block() {
  using namespace acme;
  struct D : Box<int> {};
  struct E : A { E() : Box<int>() {} };
  Use<Box> u;
  auto def = []<template<class> class C = Box>() {};
}
