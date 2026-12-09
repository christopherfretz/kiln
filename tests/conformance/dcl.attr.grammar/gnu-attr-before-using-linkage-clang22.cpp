// [dcl.attr.grammar], [dcl.link], [namespace.udecl], [namespace.udir],
// [enum.udecl], [dcl.typedef], and GNU attribute extension (WP-4954): at
// clang 22 compatibility, braced linkage specifications (`extern "C++" { ... }`
// and `extern "C" { ... }`) forward leading GNU attributes to non-template
// `using` declarations just like translation-unit scope (contrast
// gnu-attr-before-using-linkage-clang19.cpp), while namespace bodies inside
// them still reject leading GNU attributes with `expected unqualified-id`.
//@ std: c++23
//@ verify
//@ requires: clang>=22
//@ args: -ferror-limit=0

namespace N { int x; }
enum class E { a };

extern "C++" {
  __attribute__((unused)) using ExtA1 = int; // expected-error {{an attribute list cannot appear here}}
  __attribute__((aligned(3))) using ExtA2 = int; // expected-error {{an attribute list cannot appear here}}
  __attribute__(()) using ExtA3 = int; // expected-error {{an attribute list cannot appear here}}
  [[maybe_unused]] __attribute__((unused)) using ExtA4 = int; // expected-error {{an attribute list cannot appear here}}
  __attribute__((unused)) [[maybe_unused]] using ExtA5 = int; // expected-error {{an attribute list cannot appear here}}

  __attribute__(()) using N::x;
  __attribute__((aligned(3))) using N::x; // expected-error {{requested alignment is not a power of 2}}
  __attribute__((bogus_ext22)) using N::x; // expected-warning {{unknown attribute 'bogus_ext22' ignored}}
  __attribute__((using_if_exists)) using N::missing_ext22;
  [[]] __attribute__(()) using N::x;
  __attribute__(()) [[]] using N::x;

  __attribute__(()) using namespace N;
  __attribute__((aligned(3))) using namespace N; // expected-error {{requested alignment is not a power of 2}}

  __attribute__((unused)) using enum E;
  __attribute__((aligned(3))) using enum E;
  __attribute__(()) using enum E;
  __attribute__((unused)) [[maybe_unused]] using enum E; // expected-warning {{ISO C++ does not allow an attribute list to appear here}}

  template<class T> __attribute__((unused)) using ExtAT22 = T;

  namespace InnerNs {
    __attribute__((unused)) using N::x; // expected-error {{expected unqualified-id}}
    __attribute__((unused)) using namespace N; // expected-error {{expected unqualified-id}}
    __attribute__((unused)) using enum E; // expected-error {{expected unqualified-id}}
    __attribute__((unused)) using InnerA = int; // expected-error {{expected unqualified-id}}
  }
}

extern "C" {
  __attribute__((unused)) using ExtCA = int; // expected-error {{an attribute list cannot appear here}}
  __attribute__(()) using N::x;
  __attribute__(()) using namespace N;
  __attribute__((unused)) using enum E;
}

namespace Q {
  extern "C++" {
    __attribute__((unused)) using QExtA = int; // expected-error {{an attribute list cannot appear here}}
    __attribute__(()) using N::x;
    __attribute__(()) using namespace N;
    __attribute__((unused)) using enum E;
    int ok_x = x;
    E ok_a = a;
  }
}

ExtA1 ea1 = 0;
ExtCA eca = 0;
Q::QExtA qea = 0;
ExtAT22<int> eat22 = 0;
