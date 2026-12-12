// Constructor and conversion-function candidate sets (spec/ast.md
// §18.14.13): copy-initialization and direct-initialization of `Target`, and
// a conversion function template of `Src`, each discarded. No non-template
// candidate matches exactly, so clang 22 does not defer the templates.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-ctor-set.refs
#include "Inputs/discard_mark.h"
using namespace dm;
struct Sub : Str { Sub(); };
struct Target {
  template <class T, class = enable_if_t<is_convertible<T, Meta>::value>> Target(T) {}
  Target(Str) {}
};
struct Src {
  template <class T, class = enable_if_t<is_convertible<T, Meta>::value>> operator T() const;
  operator Sub() const;
};
Target t1 = Sub();
Target t2(Sub{});
Str s1 = Src{};
