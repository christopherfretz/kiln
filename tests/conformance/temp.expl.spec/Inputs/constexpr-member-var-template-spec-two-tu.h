#pragma once

// [dcl.constexpr]/1, [dcl.inline], [temp.expl.spec]:
// Shared header included by two translation units. Every `constexpr` static
// member variable-template explicit specialization and sibling `inline`
// specialization must deduplicate across TUs (comdat) with one address.

template <class T> struct O {
  template <class U> static constexpr int v = 1;
  template <class U> static constexpr int iv = 2;
  template <class U> static int m;
  template <class U> static constexpr int v_decl_only = 3;
};
template <> template <> constexpr int O<char>::v<long> = 32;
template <> template <> inline constexpr int O<char>::iv<long> = 52;
template <> template <> inline int O<char>::m<long> = 63;
extern template struct O<char>;

struct S {
  template <class U> static constexpr int v = 1;
};
template <> constexpr int S::v<long> = 41;

template <class T> struct SpecO {
  template <class U> static constexpr int v = 1;
};
template <> struct SpecO<char> {
  template <class U> static constexpr int v = 2;
};
template <> constexpr int SpecO<char>::v<long> = 47;

template <class T> constexpr int g_ic = 1;
template <> inline constexpr int g_ic<int> = 74;

template <class T> int g_i = 1;
template <> inline int g_i<int> = 85;

template <class T> struct M {
  static const int s;
  static int is;
};
template <> constexpr int M<char>::s = 96;
template <> inline int M<char>::is = 107;

template <class T> struct CSpec {
  static constexpr int s = 1;
};
template <> struct CSpec<char> {
  static constexpr int s = 118;
};

template <class T> struct CSpecRedecl {
  static constexpr int s = 1;
};
template <> struct CSpecRedecl<char> {
  static constexpr int s = 129;
};
constexpr int CSpecRedecl<char>::s;

struct Addrs {
  const int *o_v;
  const int *o_iv;
  int *o_m;
  const int *s_v;
  const int *spec_o_v;
  const int *g_ic_p;
  int *g_i_p;
  const int *m_s;
  int *m_is;
  const int *cspec_s;
  const int *cspec_redecl_s;
  const int *o_v_decl_only;
};

Addrs from_tu2();
