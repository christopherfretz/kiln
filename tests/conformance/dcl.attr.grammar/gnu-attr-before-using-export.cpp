// [dcl.attr.grammar], [module.interface], [namespace.udecl], [namespace.udir],
// [enum.udecl], [dcl.typedef], and GNU attribute extension (WP-4954): leading
// GNU `__attribute__((...))` specifiers before non-template `using` inside
// `export { ... }` or `export <decl>` are rejected with
// `expected unqualified-id` in both clang 19 and clang 22, while pure C++11
// prefixes and exported alias templates with leading GNU attributes remain
// dispatched to `using`.
//@ std: c++23
//@ verify
//@ args: -ferror-limit=0

export module M;

export namespace N { int x; }
export enum class E { a };

export {
  __attribute__((unused)) using BadExpA = int; // expected-error {{expected unqualified-id}}
  __attribute__((aligned(3))) using BadExpA2 = int; // expected-error {{expected unqualified-id}}
  __attribute__(()) using BadExpA3 = int; // expected-error {{expected unqualified-id}}
  __attribute__((unused)) [[maybe_unused]] using BadExpA4 = int; // expected-error {{'maybe_unused' attribute cannot be applied to types}} expected-error {{expected unqualified-id}}
  [[maybe_unused]] __attribute__((unused)) using BadExpA5 = int; // expected-error {{expected unqualified-id}}

  __attribute__((unused)) using N::x; // expected-error {{expected unqualified-id}}
  __attribute__((unused)) using namespace N; // expected-error {{expected unqualified-id}}
  __attribute__((unused)) using enum E; // expected-error {{expected unqualified-id}}

  // Pure C++11 prefixes and alias templates still dispatch to `using`.
  [[]] using GoodExpA = int; // expected-error {{an attribute list cannot appear here}}
  [[]] using N::x;
  [[]] using namespace N;
  [[]] using enum E;
  template<class T> __attribute__((unused)) using ExpAT = T;
}

export __attribute__((unused)) using BadExpSingleA = int; // expected-error {{expected unqualified-id}}
export __attribute__((unused)) using N::x; // expected-error {{expected unqualified-id}}
export __attribute__((unused)) using namespace N; // expected-error {{expected unqualified-id}}
export __attribute__((unused)) using enum E; // expected-error {{expected unqualified-id}}
export [[]] using GoodExpSingleA = int; // expected-error {{an attribute list cannot appear here}}
export template<class T> __attribute__((unused)) using ExpSingleAT = T;

namespace Q {
  export {
    __attribute__((unused)) using N::x; // expected-error {{expected unqualified-id}}
    __attribute__((unused)) using namespace N; // expected-error {{expected unqualified-id}}
    __attribute__((unused)) using enum E; // expected-error {{expected unqualified-id}}
    [[]] using N::x;
  }
  export __attribute__((unused)) using N::x; // expected-error {{expected unqualified-id}}
}

GoodExpA gea = 0;
GoodExpSingleA gesa = 0;
ExpAT<int> eat = 0;
ExpSingleAT<int> esat = 0;
