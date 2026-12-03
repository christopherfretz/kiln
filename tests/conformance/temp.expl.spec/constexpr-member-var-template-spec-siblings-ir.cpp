// [dcl.constexpr]/1, [dcl.inline], [temp.expl.spec] (WP-4071):
// IR linkage parity with clang across sibling variable-template and static data
// member explicit/partial specialization forms in C++20:
// - in-class CWG 727 `constexpr` member var-template explicit specializations
//   (used -> `linkonce_odr` comdat, unused -> omitted, with out-of-line
//   redundant redecl -> `weak_odr` comdat even when unused)
// - in-class `constexpr` member var-template partial specialization
//   (`linkonce_odr` comdat)
// - out-of-line non-defining decl followed by `constexpr` def (`weak_odr`
//   comdat even when unused)
// - explicit `inline` member and non-member var-template explicit specs
//   (`linkonce_odr` comdat, omitted when unused)
// - non-member `constexpr` var-template explicit spec without `inline` (strong
//   `dso_local constant`, not implicitly inline)
// - non-`constexpr` `const` and mutable member var-template explicit specs
//   (strong `dso_local`)
// - static data member explicit specs (`constexpr` -> `weak_odr` comdat,
//   `inline constexpr` -> `linkonce_odr` comdat, non-`constexpr` `const` spec
//   of a `constexpr` primary -> strong `dso_local constant`).
//@ expect: ir
//@ std: c++20

// In-class CWG 727 constexpr member variable-template explicit specializations.
template <class T> struct CwgO {
  template <class U> static constexpr int v = 1;
  template <> constexpr int v<long> = 32;
  template <> constexpr int v<short> = 33;
};
CwgO<char> cwgo_inst;

struct CwgS {
  template <class U> static constexpr int v = 1;
  template <> constexpr int v<long> = 34;
  template <> constexpr int v<short> = 35;
  template <> constexpr int v<double> = 36;
  template <class U> static constexpr int p = 1;
  template <class U> static constexpr int p<U *> = 37;
};
template <> constexpr int CwgS::v<double>;

// Out-of-line decl-then-def constexpr member variable-template specialization.
struct DeclThenDef {
  template <class U> static const int v;
};
template <> const int DeclThenDef::v<long>;
template <> constexpr int DeclThenDef::v<long> = 38;
template <> const int DeclThenDef::v<short>;
template <> inline constexpr int DeclThenDef::v<short> = 39;
template <> const int DeclThenDef::v<double>;
template <> inline constexpr int DeclThenDef::v<double> = 40;

// Non-constexpr inline, const, and mutable member var-template explicit specs.
template <class T> struct MemO {
  template <class U> static int iv;
  template <class U> static const int cv = 1;
  template <class U> static int mv;
};
template <> template <> inline int MemO<char>::iv<long> = 41;
template <> template <> inline int MemO<char>::iv<short> = 42;
template <> template <> const int MemO<char>::cv<long> = 43;
template <> template <> int MemO<char>::mv<long> = 44;

// Non-member variable-template explicit specializations.
template <class T> constexpr int g_c = 1;
template <> constexpr int g_c<int> = 45;
template <class T> inline constexpr int g_p_ic = 1;
template <> constexpr int g_p_ic<int> = 46;
template <class T> constexpr int g_ic = 1;
template <> inline constexpr int g_ic<int> = 47;
template <> inline constexpr int g_ic<long> = 48;
template <class T> int g_i = 1;
template <> inline int g_i<int> = 49;

// Static data members of class templates and explicit specializations.
template <class T> struct M {
  static const int s;
  static const int ics;
  static int is;
};
template <> constexpr int M<char>::s = 50;
template <> inline constexpr int M<char>::ics = 51;
template <> inline int M<char>::is = 52;

template <class T> struct M2 {
  static constexpr int s = 1;
};
template <> const int M2<char>::s = 53;

template <class T> struct CSpec {
  static constexpr int s = 1;
};
template <> struct CSpec<char> {
  static constexpr int s = 54;
  static constexpr int u = 55;
};
constexpr int CSpec<char>::u;

const int *use_const() {
  static const int *ps[] = {
      &CwgO<char>::v<long>,
      &CwgS::v<long>,
      &CwgS::p<int *>,
      &DeclThenDef::v<short>,
      &MemO<char>::cv<long>,
      &g_c<int>,
      &g_p_ic<int>,
      &g_ic<int>,
      &M<char>::ics,
      &M2<char>::s,
      &CSpec<char>::s,
  };
  return ps[0];
}

int *use_mut() {
  static int *ps[] = {
      &MemO<char>::iv<long>,
      &MemO<char>::mv<long>,
      &g_i<int>,
      &M<char>::is,
  };
  return ps[0];
}
