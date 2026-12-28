// `unused` on a friend declaration of a class template or of a class in a
// template that is not the first one: a variable of a specialization is not
// reported as unused, wherever the definition stands. No diagnostic here.
// spec/sema-templates.md "Attributes of a specialization",
// docs/status/deviations.md (WP-5800).
//
// All 8 shapes: g++ 13, 14 and 16.1 do not warn, and kiln with them. clang 22
// and 19 warn "unused variable", as kiln did before WP-5800: they do not take
// the friend's attribute where the definition stands at namespace scope or
// out of the class.
//@ expect: compile-ok
//@ std: c++20
//@ args: -Wall
//@ strict-diags
//@ skip(clang): clang warns "unused variable" for all 8, kiln follows g++
#define UNUSED __attribute__((unused))
// 1. At namespace scope, after a plain declaration.
// kiln, g++: silent; clang 22/19, kiln before WP-5800: warning.
template <class T> struct Later;
struct F1 { template <class T> friend struct UNUSED Later; };
template <class T> struct Later { T i; };
// 2. After another friend declaration.
// kiln, g++: silent; clang 22/19, kiln before WP-5800: warning.
struct F2 { template <class T> friend struct TwoFriends; };
struct F3 { template <class T> friend struct UNUSED TwoFriends; };
template <class T> struct TwoFriends { T i; };
// 3. With a plain redeclaration between the friend and the definition.
// kiln, g++: silent; clang 22/19, kiln before WP-5800: warning.
template <class T> struct Redeclared;
struct F4 { template <class T> friend struct UNUSED Redeclared; };
template <class T> struct Redeclared;
template <class T> struct Redeclared { T i; };
// 4. A member class template defined out of its class.
// kiln, g++: silent; clang 22/19, kiln before WP-5800: warning.
struct Class {
  template <class T> struct Out;
  template <class T> friend struct UNUSED Out;
};
template <class T> struct Class::Out { T i; };
// 5. A member class of a class template defined out of it.
// kiln, g++: silent; clang 22/19, kiln before WP-5800: warning.
template <class U> struct Template {
  struct Out;
  friend struct UNUSED Out;
};
template <class U> struct Template<U>::Out { U i; };
// 6. A member class template of an explicit specialization, defined out of it.
// kiln, g++: silent; clang 22/19, kiln before WP-5800: warning.
template <class U> struct Special;
template <> struct Special<int> {
  template <class T> struct Out;
  template <class T> friend struct UNUSED Out;
};
template <class T> struct Special<int>::Out { T i; };
// 7. The friend stands in another class.
// kiln, g++: silent; clang 22/19, kiln before WP-5800: warning.
struct Holder { template <class T> struct S; };
struct F5 { template <class T> friend struct UNUSED Holder::S; };
template <class T> struct Holder::S { T i; };
// 8. The friend stands in a class nested in the member's own.
// kiln, g++: silent; clang 22/19, kiln before WP-5800: warning.
struct Around {
  template <class T> struct S;
  struct Nested { template <class T> friend struct UNUSED Around::S; };
  template <class T> struct S { T i; };
};
void use() {
  Later<int> x1;
  TwoFriends<int> x2;
  Redeclared<int> x3;
  Class::Out<int> x4;
  Template<int>::Out x5;
  Special<int>::Out<int> x6;
  Holder::S<int> x7;
  Around::S<int> x8;
}
