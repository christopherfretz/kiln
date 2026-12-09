// [dcl.attr.grammar], [enum.udecl] (WP-4883): at clang 22 compatibility,
// leading GNU and C++11 attributes before a block-scope `using enum`
// declaration are rejected with `'...' attribute cannot be applied to a
// statement`, while empty attribute lists and namespace-scope GNU attributes
// remain accepted (contrast block-gnu-attr-clang19.cpp).
//@ std: c++23
//@ verify
//@ requires: clang>=22
//@ args: -ferror-limit=0

enum class E { a };

void f() {
  __attribute__((unused)) using enum E; // expected-error {{'unused' attribute cannot be applied to a statement}}
  __attribute__((deprecated)) using enum E; // expected-error {{'deprecated' attribute cannot be applied to a statement}}
  __attribute__((unused, deprecated)) using enum E; // expected-error {{'unused' attribute cannot be applied to a statement}} expected-error {{'deprecated' attribute cannot be applied to a statement}}
  __attribute__(()) using enum E;
  [[]] using enum E;
  [[maybe_unused]] using enum E; // expected-warning {{ISO C++ does not allow an attribute list to appear here}} expected-error {{'maybe_unused' attribute cannot be applied to a statement}}
  [[gnu::unused]] using enum E; // expected-warning {{ISO C++ does not allow an attribute list to appear here}} expected-error {{'gnu::unused' attribute cannot be applied to a statement}}
  alignas(4) using enum E; // expected-warning {{ISO C++ does not allow an attribute list to appear here}} expected-error {{'alignas' attribute cannot be applied to a statement}}
  auto v = a;
  (void)v;
}

// Namespace scope controls remain accepted at clang 22.
__attribute__((unused)) using enum E;
__attribute__((deprecated)) using enum E;
__attribute__(()) using enum E;
