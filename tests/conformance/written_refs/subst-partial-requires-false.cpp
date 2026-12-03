// Substitution keys (spec/ast.md §18.14.2, §18.14.3, WP-4254): a partial
// specialization match completing through a `false` requires-expression in its
// arguments still commits its `PartialMatch` key and records an `(unresolved)`
// keyed row for the failing requirement's name instead of poisoning the scope.
// Subsequent unreached requirements stay rowless; `specs()` is unchanged with
// `-fkiln-written-ref-keys` on vs off.
//@ written-refs: subst-partial-requires-false.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20

struct S {
  struct X {
    int m;
  };
  static constexpr int k = 1;
};

struct HasAll {
  struct Nope {};
  struct X {};
  static constexpr int k = 2;
};

// 1. Failing type requirement (`typename T::Nope`) followed by unreached
//    requirements (`typename T::X`, `T::k`).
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

// 2. Failing simple-expression requirement (`T::missing`) after a passing
//    type requirement (`typename T::X`).
template <class T, bool B> struct PE {
  static constexpr int v = 0;
};
template <class T>
struct PE<T, requires {
  typename T::X;
  T::missing;
  T::k;
}> {
  static constexpr int v = 1;
};

// 3. Failing nested requirement (`requires T::k == 0`) with true/false value.
template <class T, bool B> struct PN {
  static constexpr int v = 0;
};
template <class T>
struct PN<T, requires {
  typename T::X;
  requires T::k == 0;
}> {
  static constexpr int v = 1;
};

static_assert(PP<S, false>::v == 1);
static_assert(PP<int, false>::v == 1);
static_assert(PP<HasAll, true>::v == 1);
static_assert(PE<S, false>::v == 1);
static_assert(PN<S, false>::v == 1);
