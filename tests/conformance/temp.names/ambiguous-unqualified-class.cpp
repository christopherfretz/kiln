// [class.derived.general], [basic.lookup.elab], [temp.arg.template].
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=gnu++23
//@ diag: 45:14 error "reference to 'Box' is ambiguous"
//@ diag: 40:26 note "candidate found by name lookup is 'Box'"
//@ diag: 39:43 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 46:10 error "reference to 'Box' is ambiguous"
//@ diag: 40:26 note "candidate found by name lookup is 'Box'"
//@ diag: 39:43 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 47:33 error "reference to 'Box' is ambiguous"
//@ diag: 40:26 note "candidate found by name lookup is 'Box'"
//@ diag: 39:43 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 48:7 error "reference to 'Box' is ambiguous" dup(clang)
//@ diag: 40:26 note "candidate found by name lookup is 'Box'"
//@ diag: 39:43 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 49:43 error "reference to 'Box' is ambiguous"
//@ diag: 40:26 note "candidate found by name lookup is 'Box'"
//@ diag: 39:43 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 50:38 error "reference to 'Box' is ambiguous"
//@ diag: 40:26 note "candidate found by name lookup is 'Box'"
//@ diag: 39:43 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 55:14 error "reference to 'Box' is ambiguous"
//@ diag: 40:26 note "candidate found by name lookup is 'Box'"
//@ diag: 39:43 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 56:10 error "reference to 'Box' is ambiguous"
//@ diag: 40:26 note "candidate found by name lookup is 'Box'"
//@ diag: 39:43 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 57:33 error "reference to 'Box' is ambiguous"
//@ diag: 40:26 note "candidate found by name lookup is 'Box'"
//@ diag: 39:43 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 58:7 error "reference to 'Box' is ambiguous" dup(clang)
//@ diag: 40:26 note "candidate found by name lookup is 'Box'"
//@ diag: 39:43 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 59:43 error "reference to 'Box' is ambiguous"
//@ diag: 40:26 note "candidate found by name lookup is 'Box'"
//@ diag: 39:43 note "candidate found by name lookup is 'acme::Box'"

namespace acme { template<class T> struct Box { Box(T) {} }; }
template<class T> struct Box { Box(T) {} };
template<template<class> class C> struct Use {};

namespace file {
  using namespace acme;
  struct D : Box<int> {};
  struct Box<int>* x;
  struct Friend { friend struct Box<int>; };
  Use<Box> u;
  auto def = []<template<class> class C = Box>() {};
  template<template<class> class C = Box> struct Default {};
}

void block() {
  using namespace acme;
  struct D : Box<int> {};
  struct Box<int>* x;
  struct Friend { friend struct Box<int>; };
  Use<Box> u;
  auto def = []<template<class> class C = Box>() {};
}
