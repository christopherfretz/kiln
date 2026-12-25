// GNU `aligned` with a dependent operand on an earlier declaration of a class
// template, not on its definition: the specializations do not get it, as in
// clang 19 and 22. g++ 13, 14 and 16.1 inherit it. No text decides;
// docs/status/deviations.md, spec/sema-templates.md "Attributes of a
// specialization" (WP-6275).
//@ expect: compile-ok
//@ std: c++20
//@ args: --target=aarch64-unknown-linux-gnu
//@ strict-diags
//@ diag: 20:17 warning "attribute declaration must precede definition"
//@ diag: 17:27 note "previous definition is here"
#include "Inputs/template-redecl-dependent-aligned.h"

// With a `packed` friend declaration after the definition, which is dropped
// too. g++: 32, 32, `i` at 1.
template <class T> struct ALIGNED(sizeof(T) * 8) Befriended;
template <class T> struct Befriended { char c; T i; };
struct F {
  template <class T>
  friend struct PACKED ::Befriended;
};
CHECK(Befriended<int>, 8, 4);
static_assert(__builtin_offsetof(Befriended<int>, i) == 4);
