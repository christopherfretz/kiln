// WP-4256: dependent field designators (`RefRole::Designator`) record keyed
// `SubstRef` rows in partial specialization matching (`unaccounted=0`),
// `SpecRef` rows in ordinary template instantiations, `SUBST_DEPENDENT` rows
// when still dependent (generic lambdas), and `NotReached` in empty pack
// expansions, with no regression on non-dependent designators.
//@ written-refs: subst-partial-designator.refs
//@ args: -fkiln-written-ref-keys -Wno-c99-designator
//@ std: c++20
template <class...> using void_t = void;

struct Inner {
  int b;
};
struct Agg {
  int a;
  Inner inner;
  union {
    int u;
  };
};
struct Other {
  int b;
};
struct NonAgg {
  NonAgg(int);
  int a;
};
struct S {
  static constexpr int k = 1;
};

int pick(Agg, int);
long pick(Other, double);

// Concrete aggregate with dependent value, nested braced designators, C99
// nested designator, anonymous union member, and overload-selected aggregate.
template <class T, class = void> struct PDesig {
  static constexpr int v = 0;
};
template <class T>
struct PDesig<T, void_t<decltype(Agg{.a = T::k, .inner = {.b = T::k}, .u = T::k}),
                        decltype(Agg{.inner.b = T::k}),
                        decltype(pick({.b = T::k}, 1.0))>> {
  static constexpr int v = 1;
};

// Dependent aggregate type: matches `Agg`, SFINAEs out on non-aggregates and
// aggregates lacking `.a`.
template <class T, class = void> struct PDepAgg {
  static constexpr int v = 0;
};
template <class T> struct PDepAgg<T, void_t<decltype(T{.a = 1})>> {
  static constexpr int v = 1;
};

// Variable template partial specialization with dependent designator.
template <class T, class = void> constexpr int var_desig = 0;
template <class T>
constexpr int var_desig<T, void_t<decltype(Agg{.a = T::k})>> = 1;

// `requires`-expression checking a dependent designated initializer.
template <class T, bool = requires { Agg{.a = T::k}; }> struct PReq {
  static constexpr int v = 0;
};
template <class T> struct PReq<T, true> {
  static constexpr int v = 1;
};

// Still-dependent designator in a generic lambda inside a partial argument.
template <class T, class = void> struct PLambda {
  static constexpr int v = 0;
};
template <class T>
struct PLambda<T, decltype([](auto x) { return T{.a = x}; }, void())> {
  static constexpr int v = 1;
};

// Empty and non-empty pack expansions containing a dependent designator.
template <class...> struct List {};
template <class T, class L, class = void> struct PPack {
  static constexpr int v = 0;
};
template <class T, class... Ts>
struct PPack<T, List<Ts...>, void_t<decltype(Agg{.a = Ts{}})...>> {
  static constexpr int v = 1;
};

// Non-dependent designator in a template (resolved at parse time, no regression)
// and dependent designator in a function template (`SpecRef` row).
template <class T> Agg non_dep_fn() { return Agg{.a = sizeof(T)}; }
template <class T> T dep_fn(int x) { return T{.a = x}; }

static_assert(PDesig<S>::v == 1);
static_assert(PDepAgg<Agg>::v == 1);
static_assert(PDepAgg<int>::v == 0);
static_assert(PDepAgg<NonAgg>::v == 0);
static_assert(PDepAgg<Other>::v == 0);
static_assert(var_desig<S> == 1);
static_assert(PReq<S>::v == 1);
static_assert(PLambda<Agg>::v == 1);
static_assert(PPack<S, List<>>::v == 1);
static_assert(PPack<S, List<int>>::v == 1);

Agg use_non_dep = non_dep_fn<S>();
Agg use_dep = dep_fn<Agg>(2);
