#pragma once

// [temp.expl.spec]/14, [dcl.constexpr]/1 (CWG 727, WP-4159):
// Shared header included by two TUs:
// - `const int O<char>::I<int>::Nn::x_decl` and `y_decl` are declaration-only
//   in both TUs (must not emit duplicate strong definitions);
// - `constexpr int O<char>::I<int>::Nn::cx_def = 72` and
//   `inline constexpr int O<char>::I<int>::Nn::icx_def = 73` are inline and
//   deduplicate across TUs via COMDAT with one object address;
// - `constexpr int O<char>::I<int>::Nn::x_only_decl;` is valid in C++17+ when
//   not odr-used.

template <class T> struct O {
  template <class U> struct I;
  template <> struct I<int> {
    struct Nn {
      static constexpr int x_only_decl = 7;
      static constexpr int x_decl = 7;
      static const int y_decl = 8;
      static const int z_no_inclass;
      static constexpr int cx_def = 7;
      static constexpr int icx_def = 7;
      static constexpr int cx_tu1_only = 7;
    };
  };
};

constexpr int O<char>::I<int>::Nn::x_only_decl;
const int O<char>::I<int>::Nn::x_decl;
const int O<char>::I<int>::Nn::y_decl;
const int O<char>::I<int>::Nn::z_no_inclass;
constexpr int O<char>::I<int>::Nn::cx_def = 72;
inline constexpr int O<char>::I<int>::Nn::icx_def = 73;

struct NnAddrs {
  const int *x_decl;
  const int *z_no_inclass;
  const int *cx_def;
  const int *icx_def;
  const int *cx_tu1_only;
  int y_val;
};

NnAddrs from_tu2();
