// [dcl.attr.grammar], [dcl.link], [namespace.udecl], [namespace.udir],
// [enum.udecl], [dcl.typedef], and GNU attribute extension (WP-4954): at
// clang 19 compatibility, braced linkage specifications (`extern "C++" { ... }`
// and `extern "C" { ... }`) do not forward leading GNU attributes to
// non-template `using` declarations and reject them with
// `expected unqualified-id`, matching namespace bodies (contrast
// gnu-attr-before-using-linkage-clang22.cpp). Pure C++11/`alignas` prefixes
// and alias templates remain accepted.
//@ std: c++23
//@ verify
//@ requires: clang<22
//@ args: -ferror-limit=0

namespace N { int x; }
enum class E { a };

extern "C++" {
  __attribute__((unused)) using BadA1 = int; // expected-error {{expected unqualified-id}}
  __attribute__((aligned(3))) using BadA2 = int; // expected-error {{expected unqualified-id}}
  __attribute__(()) using BadA3 = int; // expected-error {{expected unqualified-id}}
  __attribute__((bogus_ext19)) using BadA4 = int; // expected-error {{expected unqualified-id}}
  [[maybe_unused]] __attribute__((unused)) using BadA5 = int; // expected-error {{expected unqualified-id}}
  __attribute__((unused)) [[maybe_unused]] using BadA6 = int; // expected-error {{'maybe_unused' attribute cannot be applied to types}} expected-error {{expected unqualified-id}}

  __attribute__((unused)) using N::x; // expected-error {{expected unqualified-id}}
  __attribute__((aligned(3))) using N::x; // expected-error {{expected unqualified-id}}
  __attribute__(()) using N::x; // expected-error {{expected unqualified-id}}
  __attribute__((bogus_ext19)) using N::x; // expected-error {{expected unqualified-id}}
  __attribute__((deprecated(123))) using N::x; // expected-error {{expected string literal as argument of 'deprecated' attribute}} expected-error {{expected unqualified-id}}
  [[maybe_unused]] __attribute__((unused)) using N::x; // expected-error {{expected unqualified-id}}
  __attribute__((unused)) [[maybe_unused]] using N::x; // expected-error {{'maybe_unused' attribute cannot be applied to types}} expected-error {{expected unqualified-id}}

  __attribute__((unused)) using namespace N; // expected-error {{expected unqualified-id}}
  __attribute__((aligned(3))) using namespace N; // expected-error {{expected unqualified-id}}
  __attribute__(()) using namespace N; // expected-error {{expected unqualified-id}}

  __attribute__((unused)) using enum E; // expected-error {{expected unqualified-id}}
  __attribute__((aligned(3))) using enum E; // expected-error {{expected unqualified-id}}
  __attribute__(()) using enum E; // expected-error {{expected unqualified-id}}

  // Pure C++11/`alignas` prefixes and alias templates still work.
  [[]] using GoodCxxA = int; // expected-error {{an attribute list cannot appear here}}
  [[]] using N::x;
  [[]] using namespace N;
  [[]] using enum E;
  template<class T> __attribute__((unused)) using ExtAT19 = T;
}

extern "C" {
  __attribute__((unused)) using BadC1 = int; // expected-error {{expected unqualified-id}}
  __attribute__((unused)) using N::x; // expected-error {{expected unqualified-id}}
  __attribute__((unused)) using namespace N; // expected-error {{expected unqualified-id}}
  __attribute__((unused)) using enum E; // expected-error {{expected unqualified-id}}
  [[]] using N::x;
}

namespace Q {
  extern "C++" {
    __attribute__((unused)) using N::x; // expected-error {{expected unqualified-id}}
    __attribute__((unused)) using namespace N; // expected-error {{expected unqualified-id}}
    __attribute__((unused)) using enum E; // expected-error {{expected unqualified-id}}
    __attribute__((unused)) using QExtA = int; // expected-error {{expected unqualified-id}}
    [[]] using N::x;
  }
}

GoodCxxA gca = 0;
ExtAT19<int> eat19 = 0;
