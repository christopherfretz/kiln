// Ordinary lookup also finds the function template.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=gnu++23
//@ diag: 45:7 error "reference to 'Box' is ambiguous" dup(clang)
//@ diag: 40:26 note "candidate found by name lookup is 'Box'"
//@ diag: 39:40 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 46:43 error "reference to 'Box' is ambiguous"
//@ diag: 40:26 note "candidate found by name lookup is 'Box'"
//@ diag: 39:40 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 47:3 error "reference to 'Box' is ambiguous"
//@ diag: 40:26 note "candidate found by name lookup is 'Box'"
//@ diag: 39:40 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 48:16 error "reference to 'Box' is ambiguous"
//@ diag: 40:26 note "candidate found by name lookup is 'Box'"
//@ diag: 39:40 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 49:16 error "reference to 'Box' is ambiguous"
//@ diag: 40:26 note "candidate found by name lookup is 'Box'"
//@ diag: 39:40 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 50:38 error "reference to 'Box' is ambiguous"
//@ diag: 40:26 note "candidate found by name lookup is 'Box'"
//@ diag: 39:40 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 55:7 error "reference to 'Box' is ambiguous" dup(clang)
//@ diag: 40:26 note "candidate found by name lookup is 'Box'"
//@ diag: 39:40 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 56:43 error "reference to 'Box' is ambiguous"
//@ diag: 40:26 note "candidate found by name lookup is 'Box'"
//@ diag: 39:40 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 57:3 error "reference to 'Box' is ambiguous"
//@ diag: 40:26 note "candidate found by name lookup is 'Box'"
//@ diag: 39:40 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 58:16 error "reference to 'Box' is ambiguous"
//@ diag: 40:26 note "candidate found by name lookup is 'Box'"
//@ diag: 39:40 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 59:16 error "reference to 'Box' is ambiguous"
//@ diag: 40:26 note "candidate found by name lookup is 'Box'"
//@ diag: 39:40 note "candidate found by name lookup is 'acme::Box'"

namespace acme { template<class T> int Box(T); }
template<class T> struct Box { Box(T) {} };
template<template<class> class C> struct Use {};

namespace file {
  using namespace acme;
  Use<Box> u;
  auto def = []<template<class> class C = Box>() {};
  Box b{1};
  auto p = new Box{1};
  auto value = Box{1};
  template<template<class> class C = Box> struct Default {};
}

void block() {
  using namespace acme;
  Use<Box> u;
  auto def = []<template<class> class C = Box>() {};
  Box b{1};
  auto p = new Box{1};
  auto value = Box{1};
}
