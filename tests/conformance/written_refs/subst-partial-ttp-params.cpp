// WP-4255: template template parameter heads of partial specializations are
// checked inside the `PartialMatch` key scope, recording keyed rows with
// `unaccounted=0` and zero template-level `spec=` rows (matching or failing
// SFINAE), for class, variable, nested-TTP, repeated-type, foreign-TTP, and
// member partial specializations.
//@ written-refs: subst-partial-ttp-params.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
struct S {
  struct X {
    template <class U> struct Z {
      using type = U;
    };
  };
};
struct SBad {};

template <int *> struct IntHolder {};
template <long *> struct LongHolder {};
template <int *, int *> struct PairHolder {};
template <template <int *> class U> struct OuterHolder {};

// Class template partial specialization: exact repro + SFINAE fallback.
template <class T, class Q> struct PP {
  static constexpr int v = 0;
};
template <class T, template <typename T::X::template Z<int>::type *> class TT>
struct PP<T, TT<nullptr>> {
  static constexpr int v = 1;
};

// Variable template partial specialization: matching + SFINAE fallback.
template <class T, class Q> constexpr int var_pp = 0;
template <class T, template <typename T::X::template Z<int>::type *> class TT>
constexpr int var_pp<T, TT<nullptr>> = 1;

// Nested template template parameter with dependent NTTP type.
template <class T, class Q> struct PNested {
  static constexpr int v = 0;
};
template <class T,
          template <template <typename T::X::template Z<int>::type *> class U>
          class TT>
struct PNested<T, TT<IntHolder>> {
  static constexpr int v = 1;
};

// Repeated identical dependent type in TTP parameter list.
template <class T, class Q> struct PPair {
  static constexpr int v = 0;
};
template <class T,
          template <typename T::X::template Z<int>::type *,
                    typename T::X::template Z<int>::type *>
          class TT>
struct PPair<T, TT<nullptr, nullptr>> {
  static constexpr int v = 1;
};

// Foreign TTP parameter inside a partial argument must stay on `Foo`, not
// leak into `PForeign`'s key scope.
template <class U, template <typename U::X::template Z<int>::type *> class TT>
struct Foo {};
template <class T, class Q> struct PForeign {
  static constexpr int v = 0;
};
template <class T> struct PForeign<T, Foo<T, IntHolder>> {
  static constexpr int v = 1;
};

// Member partial specialization with TTP head.
template <class O> struct Enclosing {
  template <class T, class Q> struct MP {
    static constexpr int v = 0;
  };
  template <class T, template <typename T::X::template Z<int>::type *> class TT>
  struct MP<T, TT<nullptr>> {
    static constexpr int v = 1;
  };
};

static_assert(PP<S, IntHolder<nullptr>>::v == 1);
static_assert(PP<S, LongHolder<nullptr>>::v == 0);
static_assert(PP<SBad, IntHolder<nullptr>>::v == 0);

static_assert(var_pp<S, IntHolder<nullptr>> == 1);
static_assert(var_pp<S, LongHolder<nullptr>> == 0);
static_assert(var_pp<SBad, IntHolder<nullptr>> == 0);

static_assert(PNested<S, OuterHolder<IntHolder>>::v == 1);
static_assert(PPair<S, PairHolder<nullptr, nullptr>>::v == 1);
static_assert(PForeign<S, Foo<S, IntHolder>>::v == 1);
static_assert(Enclosing<int>::MP<S, IntHolder<nullptr>>::v == 1);
