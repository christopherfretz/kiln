// [class.mem.general]/1, [dcl.pre], [dcl.typedef], [namespace.udecl],
// [enum.udecl] (WP-4883): an attribute-specifier-seq before a member
// alias-declaration or member alias template is ill-formed even when empty
// (`[[]]`, `[[ ]]`, `[[]][[]]`, `[[,]]`), while attributes after the alias
// identifier and empty `[[ ]]` before using-declarations / using-enum are
// accepted (matching clang 19 and clang 22).
//@ std: c++23
//@ verify
//@ args: -ferror-limit=0

struct D {};
struct Base { int x; };
enum class E { a };

struct C : Base {
  [[]] using Z1 = D; // expected-error {{an attribute list cannot appear here}}
  [[ ]] using Z2 = D; // expected-error {{an attribute list cannot appear here}}
  [[]][[]] using Z3 = D; // expected-error {{an attribute list cannot appear here}}
  [[,]] using Z4 = D; // expected-error {{an attribute list cannot appear here}}
  [[maybe_unused]] using Z5 = D; // expected-error {{an attribute list cannot appear here}}
  [[unknown_attr]] using Z6 = D; // expected-error {{an attribute list cannot appear here}}
  alignas(int) using Z7 = D; // expected-error {{an attribute list cannot appear here}}
  alignas(16) [[]] using Z8 = D; // expected-error {{an attribute list cannot appear here}}
  [[]] alignas(16) using Z9 = D; // expected-error {{an attribute list cannot appear here}}
  [[]] using Z10 [[]] = D; // expected-error {{an attribute list cannot appear here}}
  __attribute__(()) using Z11 = D; // expected-error {{expected member name or ';' after declaration specifiers}}
  template<class T> [[]] using AT1 = T; // expected-error {{an attribute list cannot appear here}}
  template<class T> [[ ]] using AT2 = T; // expected-error {{an attribute list cannot appear here}}
  template<class T> [[maybe_unused]] using AT3 = T; // expected-error {{an attribute list cannot appear here}}
  template<class T> alignas(int) using AT4 = T; // expected-error {{an attribute list cannot appear here}}

  // Valid controls.
  using Good1 [[]] = D;
  using Good2 [[maybe_unused]] = D;
  template<class T> using GoodAT [[]] = T;
  [[]] using Base::x;
  [[]] using enum E;
};

// Recovery: the aliases and alias templates are still declared.
C::Z1 z1;
C::AT1<int> at1;
C::Good1 g1;
C::GoodAT<int> gat1;

template<class T>
struct CT {
  [[]] using M = T; // expected-error {{an attribute list cannot appear here}}
  template<class U> [[]] using MT = U; // expected-error {{an attribute list cannot appear here}}
  using GoodM [[]] = T;
};

CT<int>::M cm;
CT<int>::MT<int> cmt;
CT<int>::GoodM cgm;
