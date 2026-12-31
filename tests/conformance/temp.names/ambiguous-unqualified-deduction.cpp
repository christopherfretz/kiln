// [dcl.type.class.deduct] Lookup precedes deduction.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=gnu++23
//@ diag: 30:3 error "reference to 'Box' is ambiguous"
//@ diag: 25:26 note "candidate found by name lookup is 'Box'"
//@ diag: 24:43 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 31:16 error "reference to 'Box' is ambiguous"
//@ diag: 25:26 note "candidate found by name lookup is 'Box'"
//@ diag: 24:43 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 32:16 error "reference to 'Box' is ambiguous"
//@ diag: 25:26 note "candidate found by name lookup is 'Box'"
//@ diag: 24:43 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 37:3 error "reference to 'Box' is ambiguous"
//@ diag: 25:26 note "candidate found by name lookup is 'Box'"
//@ diag: 24:43 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 38:16 error "reference to 'Box' is ambiguous"
//@ diag: 25:26 note "candidate found by name lookup is 'Box'"
//@ diag: 24:43 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 39:16 error "reference to 'Box' is ambiguous"
//@ diag: 25:26 note "candidate found by name lookup is 'Box'"
//@ diag: 24:43 note "candidate found by name lookup is 'acme::Box'"

namespace acme { template<class T> struct Box { Box(T) {} }; }
template<class T> struct Box { Box(T) {} };
template<template<class> class C> struct Use {};

namespace file {
  using namespace acme;
  Box b{1};
  auto p = new Box{1};
  auto value = Box{1};
}

void block() {
  using namespace acme;
  Box b{1};
  auto p = new Box{1};
  auto value = Box{1};
}
