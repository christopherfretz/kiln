// [meta.reflection.queries], [class.compare.secondary]/2: is_deleted of a
// defaulted `<` or `!=` whose rewritten comparison gives a class that has no
// comparison with 0, or no conversion to bool (WP-5610).
//@ expect: compile-ok
//@ args: -freflection -I tests/support
//@ skip(clang): clang 19 does not implement P2996 reflection
#include "kiln_meta_queries.h"
struct X {};
struct Less { friend bool operator<(Less, int); };
struct D {
  X operator<=>(const D&) const;
  X operator==(const D&) const;
  bool operator<(const D&) const = default;
  bool operator!=(const D&) const = default;
};
struct U {
  Less operator<=>(const U&) const;
  bool operator==(const U&) const;
  bool operator<(const U&) const = default;
  bool operator!=(const U&) const = default;
};
static_assert(std::meta::is_deleted(^^D::operator<) && std::meta::is_deleted(^^D::operator!=));
static_assert(!std::meta::is_deleted(^^U::operator<) && !std::meta::is_deleted(^^U::operator!=));
