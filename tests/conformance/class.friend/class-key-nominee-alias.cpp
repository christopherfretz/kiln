//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 10:27 error "type alias 'Alias' cannot be referenced with the 'class' specifier"
//@ diag: 8:26 note "declared here"

namespace legacy {
  namespace impl { using Alias = int; }
  using namespace impl;
  struct C { friend class Alias; };
}
