// A failed reflection substitution (`std::meta::substitute` and
// `std::meta::can_substitute`) commits Failed keys for alias and
// default-argument substitutions without leaving ordinary misses.
//@ std: c++26
//@ args: -freflection -I tests/support -fkiln-written-ref-keys
//@ written-refs: failed-meta-substitute.refs
//@ skip(clang): clang does not implement P2996 reflection

#include "kiln_meta.h"

struct Empty {};
template<class T> using AliasType = typename T::type;
template<class T, class U = typename T::type> struct DefaultType { U value; };

consteval bool try_substitute(std::meta::info tmpl, std::meta::info arg) {
  try {
    (void)std::meta::substitute(tmpl, {arg});
    return true;
  } catch (std::meta::exception &) {
    return false;
  }
}

static_assert(!try_substitute(^^AliasType, ^^Empty));
static_assert(!try_substitute(^^DefaultType, ^^Empty));
static_assert(!std::meta::can_substitute(^^AliasType, {^^Empty}));
static_assert(!std::meta::can_substitute(^^DefaultType, {^^Empty}));
