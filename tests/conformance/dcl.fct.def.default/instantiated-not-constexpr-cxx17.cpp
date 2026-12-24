// [dcl.fct.def.default]/3, [dcl.constexpr]/7 (CWG1358, WP-5852): a member
// defaulted in a class template is constexpr in a specialization only where
// the implicit one would be, as in any class. One declared constexpr stays so.
//@ expect: compile-fail
//@ std: c++17
//@ strict-diags
//@ diag: 32:15 error "constexpr function never produces a constant expression"
//@ diag: 33:15 note "non-constexpr constructor 'Uninit' cannot be used in a constant expression"
//@ diag: 19:3 note "declared here"
//@ diag: 38:13 error "constexpr constructor never produces a constant expression"
//@ diag: 38:13 note "non-constexpr constructor 'Uninit' cannot be used in a constant expression"
//@ diag: 19:3 note "declared here"
//@ diag: 56:24 error "constexpr variable 'variant' must be initialized by a constant expression"
//@ diag: 56:24 note "non-constexpr constructor 'Variant' cannot be used in a constant expression"
//@ diag: 53:3 note "declared here"
template <class T> struct Uninit {
  T y = 1;
  T z;
  Uninit() = default;
};
template <class T> struct Written {
  T y = 1;
  T z;
  constexpr Written() = default;
};
template <class T> struct Init {
  T y = 1;
  Init() = default;
  constexpr Init(int) : Init() {}
};

constexpr int uninit() {
  Uninit<int> u;
  return u.y;
}
struct Outer {
  Uninit<int> u;
  constexpr Outer() {}
};

struct Uses {
  Written<int> w;
  constexpr Uses() {}
};
constexpr Init<int> init(1);
static_assert(init.y == 1);

template <class T> struct Variant : Init<T> {
  union {
    T a;
    char b;
  };
  Variant() = default;
  constexpr Variant(int) : Variant() {}
};
constexpr Variant<int> variant{};
