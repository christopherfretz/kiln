// [temp.dep.type]/5.4, /6 (WP-4384, WP-4801): qualified type lookup into a
// class with a dependent base still finds types declared in non-dependent
// bases (matching GCC; clang treats such names as dependent), qualified
// expression lookup into an inherited member (`VD::V`) is re-looked up at
// instantiation and succeeds when instantiation finds the same declaration
// (`VD<VPass>::V == 1`; when `VMid::V` dominates `VBase::V`, `[temp.dep.type]/6`
// diagnoses ambiguity, covered by `dependent-base-qualified-member-dominance.cpp`),
// and names not found in the class or its non-dependent bases stay dependent
// and resolve at instantiation.
// Regression coverage for:
// - instantiation-time re-lookup of `VD<VPass>::V` (same `VBase::V` -> 1)
//   and definition-time lookup of `typename VD::VT` / unqualified `V`, `VT`
// - `using In2::f; using typename In2::type;` where `In2` has a dependent base
// - `struct D::Tag`, `enum D::En`, and `friend struct D::Tag`
// - out-of-line `typename D<T>::type D<T>::f()` matching in-class `type f();`
// - `sizeof(D::Tag)` without `typename`
// - transitive dependent bases (`Outer<T>::Mid : T`, `Inner : B, Mid`)
//@ expect: run
//@ skip(clang): clang treats qualified type lookup into a class with a dependent base as dependent instead of searching non-dependent bases ([temp.dep.type]/5.4)
//@ stdout: 1 1 1 1 7 42 4 10 1 1 1 1 1 1
extern "C" int printf(const char*, ...);

struct VBase {
  static constexpr int V = 1;
  using VT = char;
  using Self = VBase;
};

struct VPass : virtual VBase {};

struct VMid : virtual VBase {
  static constexpr int V = 2;
  using VT = int;
};

template <class T> struct VD : virtual VBase, T {
  VD() : Self() {}
  int get_v() { return VD::V; }
  int get_vt_size() { return sizeof(typename VD::VT); }
  int get_unqual_v() { return V; }
  int get_unqual_vt_size() { return sizeof(VT); }
};

struct B {
  struct Tag { int x; };
  enum En { E1 = 7 };
  using type = int;
  static constexpr bool NQ = true;
  using NT = int;
  int bf() { return 10; }
};

template <class T> struct Base {
  static constexpr bool BQ = true;
  using BT = int;
};

// Regression: using-declarations naming inherited members through a class with
// a dependent base.
template <class T> struct O {
  struct OB {
    int f() { return 10; }
    using type = int;
  };
  struct In2 : OB, T {};
  struct In3 : In2 {
    using In2::f;
    using typename In2::type;
  };
};

// Regression: elaborated tags (`struct D::Tag`, `enum D::En`,
// `friend struct D::Tag`), out-of-line `typename D<T>::type D<T>::m()`, and
// `sizeof(D::Tag)` without `typename`.
template <class T> struct D : B, T {
  struct D::Tag tag_member;
  enum D::En enum_member = E1;
  friend struct D::Tag;
  type m();
  int tag_size() { return sizeof(D::Tag); }
};

template <class T> typename D<T>::type D<T>::m() { return 42; }

template <class T> struct C : B, Base<T> {
  int f_nq() requires (C::NQ) { return 1; }
  int f_bq() requires (C::BQ) { return 1; }
  int f_nt() requires (__is_same(typename C::NT, int)) { return 1; }
};

// Regression: transitive dependent base (`Inner -> Mid -> T`).
struct Dep {
  static constexpr bool BQ = true;
};
template <class T> struct Outer {
  struct Mid : T {
    static constexpr bool MQ = true;
  };
  struct Inner : B, Mid {
    int f_nq() requires (Inner::NQ) { return 1; }
    int f_mq() requires (Inner::MQ) { return 1; }
    int f_bq() requires (Inner::BQ) { return 1; }
  };
};

int main() {
  VD<VPass> vp;
  VD<VMid> vd;
  D<Dep> d;
  O<Dep>::In3 in3;
  O<Dep>::In3::type iv = in3.f();
  C<int> c;
  Outer<Dep>::Inner oi;
  printf(
      "%d %d %d %d %d %d %d %d %d %d %d %d %d %d\n",
      vp.get_v(),
      vd.get_vt_size(),
      vd.get_unqual_v(),
      vd.get_unqual_vt_size(),
      static_cast<int>(d.enum_member),
      d.m(),
      d.tag_size(),
      iv,
      c.f_nq(),
      c.f_bq(),
      c.f_nt(),
      oi.f_nq(),
      oi.f_mq(),
      oi.f_bq());
}
