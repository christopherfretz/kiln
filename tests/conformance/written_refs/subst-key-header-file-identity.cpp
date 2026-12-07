//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-key-header-file-identity.refs

#include "Inputs/subst-key-r5/a/cfg.h"
#include "Inputs/subst-key-r5/b/cfg.h"

#define DECLARATOR from_first
#include "Inputs/subst-key-r5/reincluded.h"
#undef DECLARATOR
#define DECLARATOR from_second
#include "Inputs/subst-key-r5/reincluded.h"
#undef DECLARATOR

struct Fixed { using type = int; };
template<class T, class F = Fixed, class D = typename F::type> struct TypeKey {};
using A = TypeKey<decltype(from_a)>;
using B = TypeKey<decltype(from_b)>;
using First = TypeKey<decltype(from_first)>;
using Second = TypeKey<decltype(from_second)>;
