// [dcl.constexpr]/1, [temp.expl.spec]/2, /14 (C++17+, CWG 727, WP-4175):
// An in-class explicit specialization of a `constexpr` (or `inline`) static
// member variable template is an in-class definition (not an out-of-class
// declaration-only [temp.expl.spec]/14 specialization), so omitting an
// initializer for a scalar type is ill-formed. Non-inline `const` in-class
// specializations, default-constructible literal class types, and out-of-class
// declaration-only `constexpr` specializations remain valid.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 29:29 error "constexpr variable 'v<int>' must be initialized by a constant expression"
//@ diag: 30:15 warning "explicit specialization cannot have a storage class"
//@ diag: 30:36 error "constexpr variable 'v<long>' must be initialized by a constant expression"
//@ diag: 31:36 error "constexpr variable 'v<short>' must be initialized by a constant expression"
//@ diag: 32:15 warning "explicit specialization cannot have a storage class"
//@ diag: 32:43 error "constexpr variable 'v<char>' must be initialized by a constant expression"
//@ diag: 34:32 error "default initialization of an object of const type 'const int'"
//@ diag: 36:15 warning "explicit specialization cannot have a storage class"
//@ diag: 43:29 error "constexpr variable 'v<int>' must be initialized by a constant expression"
//@ diag: 47:27 error "constexpr variable 'gv<int>' must be initialized by a constant expression"

struct Lit {
  constexpr Lit() = default;
  int x = 0;
};

struct S {
  template <class T> static constexpr int v = 1;
  template <> constexpr int v<int>;
  template <> static constexpr int v<long>;
  template <> inline constexpr int v<short>;
  template <> static inline constexpr int v<char>;
  template <class T> static inline const int cv = 1;
  template <> inline const int cv<int>;
  template <class T> static const int ok_c = 1;
  template <> static const int ok_c<int>;
  template <class T> static constexpr Lit ok_lit{};
  template <> constexpr Lit ok_lit<int>;
};

template <class U> struct Tpl {
  template <class T> static constexpr int v = 1;
  template <> constexpr int v<int>;
};

template <class T> constexpr int gv = 1;
template <> constexpr int gv<int>;

struct OutS {
  template <class T> static constexpr int v = 1;
};
template <> constexpr int OutS::v<int>;
