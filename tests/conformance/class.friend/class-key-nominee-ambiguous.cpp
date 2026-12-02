//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 12:27 error "reference to 'X' is ambiguous"
//@ diag: 9:10 note "candidate found by name lookup is 'legacy::X'"
//@ diag: 10:27 note "candidate found by name lookup is 'legacy::impl::X'"

namespace legacy {
  struct X {};
  namespace impl { struct X {}; }
  using namespace impl;
  struct C { friend class X; };
}
