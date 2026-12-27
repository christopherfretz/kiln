// [basic.scope.pdecl], [temp.inst]/3 (P2996R13 is_enumerable_type,
// parent_of): local-enum-in-template.cpp without the opaque declaration. An
// enumeration of a function template is reflected inside its own enumerator
// list: it is not yet enumerable, and its parent is the function. Before
// WP-5944 its parent was the enumeration itself.
//@ args: -freflection --gcc-toolchain=%{gcc_toolchain}
//@ skip(clang): clang does not implement P2996 reflection
//@ oracle: gcc
//@ expect: compile-ok
#include <meta>
template <class T> int f() {
  enum J : T { D = std::meta::is_enumerable_type(^^J) ? 2 : 1 };
  static_assert(D == 1);
  static_assert(std::meta::is_enumerable_type(^^J));
  return D;
}
template int f<int>();
template <class T> int g() {
  enum J : T { InFunction = std::meta::is_function(std::meta::parent_of(^^J)) };
  static_assert(InFunction == 1);
  return InFunction;
}
template int g<int>();
