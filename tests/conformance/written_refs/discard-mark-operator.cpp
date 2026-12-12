// Operator candidates (spec/ast.md §18.14.13): a binary operator found by
// argument-dependent lookup, with its rewritten and reversed candidates. The
// template is discarded for `int`; its keys are marked, rooted at it. The
// non-template candidates take `long`, so clang 22 does not defer it.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-operator.refs
#include "Inputs/discard_mark.h"
using namespace dm;
namespace ns {
struct A {};
template <class T, class = enable_if_t<is_convertible<T, Meta>::value>> bool operator==(A, T) { return true; }
bool operator==(A, long) { return false; }
template <class T, class = enable_if_t<is_convertible<T, Meta>::value>> bool operator<(T, A) { return true; }
bool operator<(long, A) { return false; }
} // namespace ns
bool e1 = ns::A{} == 1;
bool e2 = 1 == ns::A{};
bool l1 = 1 < ns::A{};
