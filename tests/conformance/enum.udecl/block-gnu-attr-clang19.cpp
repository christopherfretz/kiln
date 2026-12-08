// [dcl.attr.grammar], [enum.udecl] (WP-4883): at clang 19 compatibility,
// leading GNU attributes before a block-scope `using enum` declaration are
// accepted without a statement-attribute error (contrast
// block-gnu-attr-clang22.cpp).
//@ std: c++23
//@ verify
//@ requires: clang<22

enum class E { a };

void f() {
  __attribute__((unused)) using enum E;
  __attribute__((deprecated)) using enum E;
  __attribute__((unused, deprecated)) using enum E;
  __attribute__(()) using enum E;
  [[]] using enum E;
  [[maybe_unused]] using enum E; // expected-warning {{ISO C++ does not allow an attribute list to appear here}}
  [[gnu::unused]] using enum E; // expected-warning {{ISO C++ does not allow an attribute list to appear here}}
  alignas(4) using enum E; // expected-warning {{ISO C++ does not allow an attribute list to appear here}}
  auto v = a;
  (void)v;
}

// Namespace scope controls.
__attribute__((unused)) using enum E;
__attribute__((deprecated)) using enum E;
__attribute__(()) using enum E;
