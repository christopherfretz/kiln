// Class template argument deduction (spec/ast.md §18.14.14): the guide
// implied by `G`'s constructor template and a user-declared guide are each
// discarded. No other guide matches exactly, so clang 22 does not
// defer them.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-ctad.refs
#include "Inputs/discard_mark.h"
using namespace dm;
template <class T> struct G {
  template <class U, class = enable_if_t<is_convertible<U, Meta>::value>> G(T, U) {}
  G(T, Str) {}
  G(const T *) {}
};
template <class T, class = enable_if_t<is_convertible<T, Meta>::value>> G(T *) -> G<T>;
G<int> *dummy;
G g1(1, "x");
Str *ps;
G g2(ps);
