#pragma once

// [dcl.constexpr]/1, [dcl.inline], [temp.expl.spec] (CWG 727, WP-4159):
// Shared header included by two TUs for explicit specializations of `constexpr`
// static member variable templates inside a class-scope explicit specialization
// (`O<char>::I<int>::vt<long>` and `O<char>::I<int>::Nn::nvt<long>`).

template <class T> struct O {
  template <class U> struct I;
  template <> struct I<int> {
    template <class V> static constexpr int vt = 1;
    template <class V> static constexpr int ivt = 2;
    template <class V> static constexpr int vt_decl_only = 3;
    template <class V> static constexpr int cwg_vt = 4;
    template <> static constexpr int cwg_vt<long> = 94;
    struct Nn {
      template <class V> static constexpr int nvt = 5;
    };
  };
};

template <> constexpr int O<char>::I<int>::vt<long> = 91;
template <> inline constexpr int O<char>::I<int>::ivt<long> = 92;
template <> constexpr int O<char>::I<int>::Nn::nvt<long> = 95;

struct VtAddrs {
  const int *vt;
  const int *ivt;
  const int *vt_decl_only;
  const int *cwg_vt;
  const int *nvt;
};

VtAddrs vt_from_tu2();
