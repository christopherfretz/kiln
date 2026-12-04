// Substitution keys off (spec/ast.md §18.14.2, WP-4254 M1): with
// `-fkiln-written-ref-keys` off, names inside requirements in partial-
// specialization template arguments fall under the
// `PartialSpecDeductionWithoutKeys` exemption (zero `spec-miss` lines), so
// `specs()` matches the keys-on dump.
//@ written-refs: subst-partial-requires-false-keys-off.refs
//@ std: c++20

struct S {
  struct X {
    int m;
  };
  static constexpr int k = 1;
};

template <class T, bool B> struct PP {
  static constexpr int v = 0;
};
template <class T>
struct PP<T, requires {
  typename T::Nope;
  typename T::X;
  T::k;
}> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PE {
  static constexpr int v = 0;
};
template <class T>
struct PE<T, requires {
  typename T::X;
  T::missing;
}> {
  static constexpr int v = 1;
};

struct D4 {
  struct A {
    struct B {};
  };
};

template <class T, bool B> struct PQualLast {
  static constexpr int v = 0;
};
template <class T>
struct PQualLast<T, requires { T::A::nope; }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PQualCallLast {
  static constexpr int v = 0;
};
template <class T>
struct PQualCallLast<T, requires { T::A::B::nope(); }> {
  static constexpr int v = 1;
};

struct H4 {
  struct A {
    template <class X> struct M {
      using x = X;
      static constexpr int v = 1;
    };
    template <class X> static int g() { return 0; }
  };
};
struct H4U {};

template <class T, class U, bool B> struct PMArgExpr {
  static constexpr int v = 0;
};
template <class T, class U>
struct PMArgExpr<T, U, requires { T::A::template M<typename U::Nope>::v; }> {
  static constexpr int v = 1;
};

template <class T, class U, bool B> struct PTidArg {
  static constexpr int v = 0;
};
template <class T, class U>
struct PTidArg<T, U, requires { T::A::template g<typename U::Nope>(); }> {
  static constexpr int v = 1;
};

static_assert(PP<S, false>::v == 1);
static_assert(PP<int, false>::v == 1);
static_assert(PE<S, false>::v == 1);
static_assert(PQualLast<D4, false>::v == 1);
static_assert(PQualCallLast<D4, false>::v == 1);
static_assert(PMArgExpr<H4, H4U, false>::v == 1);
static_assert(PTidArg<H4, H4U, false>::v == 1);
