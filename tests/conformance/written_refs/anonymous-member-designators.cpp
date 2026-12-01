// Written-refs dump for anonymous struct and anonymous union designators
// (spec/ast.md §18.6, WP-3895): prints the file base name (never a
// cwd-relative command-line path) and each enclosing scope once, for both
// main-file and included-header declarations, including nested anonymous
// struct inside anonymous union.
//@ written-refs: anonymous-member-designators.refs
//@ args: -Wno-c99-designator
#include "Inputs/anonymous-member-designators.h"

namespace ns {
struct U {
  union {
    struct {
      int x;
    };
    float y;
  };
};
struct S {
  struct {
    int a;
  };
};
U u = { .x = 1 };
U v = { .y = 2.0f };
S s = { .a = 3 };
} // namespace ns

hdr_ns::HdrU hu = { .hx = 4 };
hdr_ns::HdrU hv = { .hy = 5.0f };
