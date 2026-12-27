// [basic.scope.pdecl], [temp.inst]/3 (P2996R13 is_enumerable_type): a member
// enumeration of a class template reflected inside its own enumerator list,
// where it is not yet enumerable. WP-5944.
//@ args: -freflection --gcc-toolchain=%{gcc_toolchain}
//@ skip(clang): clang does not implement P2996 reflection
//@ oracle: gcc
//@ expect: compile-ok
#include <meta>
template <class T> struct A {
  enum J : T { D = std::meta::is_enumerable_type(^^J) ? 2 : 1 };
};
static_assert(A<int>::D == 1);
static_assert(std::meta::is_enumerable_type(^^A<int>::J));
