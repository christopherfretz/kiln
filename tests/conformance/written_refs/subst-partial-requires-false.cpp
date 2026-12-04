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

// 4. Pack expansions inside passing requirements (H1: pack probe must not
//    record spurious `(unresolved)` rows).
template <class...> struct L {};
template <int...> struct IL {};
void vf(int);
void vf(int, int);

template <class Q, bool B> struct PFold {
  static constexpr int v = 0;
};
template <class... Ts>
struct PFold<L<Ts...>, requires { (Ts::k + ...); }> {
  static constexpr int v = 1;
};

template <class Q, bool B> struct PCall {
  static constexpr int v = 0;
};
template <class... Ts>
struct PCall<L<Ts...>, requires { vf(Ts::k...); }> {
  static constexpr int v = 1;
};

template <class Q, bool B> struct PInit {
  static constexpr int v = 0;
};
template <class... Ts>
struct PInit<L<Ts...>, requires { IL<Ts::k...>{}; }> {
  static constexpr int v = 1;
};

template <class Q, bool B> struct PNestedPack {
  static constexpr int v = 0;
};
template <class... Ts>
struct PNestedPack<L<Ts...>, requires { requires ((Ts::k + ...) > 0); }> {
  static constexpr int v = 1;
};

static_assert(PFold<L<S>, true>::v == 1);
static_assert(PFold<L<S, HasAll>, true>::v == 1);
static_assert(PCall<L<S>, true>::v == 1);
static_assert(PCall<L<S, HasAll>, true>::v == 1);
static_assert(PInit<L<S>, true>::v == 1);
static_assert(PNestedPack<L<S>, true>::v == 1);

// 5. Failing middle nested-name-specifier components (H2: `(unresolved)` lands
//    on the failing component `Nope`/`Miss`, never dropped or blamed on the
//    trailing unreached name).
template <class T, bool B> struct PMidType {
  static constexpr int v = 0;
};
template <class T>
struct PMidType<T, requires { typename T::Nope::Deeper; }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PMidTmplType {
  static constexpr int v = 0;
};
template <class T>
struct PMidTmplType<T, requires { typename T::template Miss<int>::type; }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PMidExpr {
  static constexpr int v = 0;
};
template <class T>
struct PMidExpr<T, requires { T::Nope::v; }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PMidTmplExpr {
  static constexpr int v = 0;
};
template <class T>
struct PMidTmplExpr<T, requires { T::template Miss<int>::v; }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PMidPrefix {
  static constexpr int v = 0;
};
template <class T>
struct PMidPrefix<T, requires { typename T::X::Nope::Deeper; }> {
  static constexpr int v = 1;
};

static_assert(PMidType<S, false>::v == 1);
static_assert(PMidType<int, false>::v == 1);
static_assert(PMidTmplType<S, false>::v == 1);
static_assert(PMidTmplType<int, false>::v == 1);
static_assert(PMidExpr<S, false>::v == 1);
static_assert(PMidExpr<int, false>::v == 1);
static_assert(PMidTmplExpr<S, false>::v == 1);
static_assert(PMidTmplExpr<int, false>::v == 1);
static_assert(PMidPrefix<S, false>::v == 1);

// 6. Qualified expressions failing on their LAST component (H3: bound prefix
//    components keep their resolved rows beside the terminal `(unresolved)`
//    row).
struct D4 {
  struct A {
    struct B {};
    using w = int;
  };
};
struct TAnoc {
  template <class U> struct A {};
  struct B {};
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

template <class T, bool B> struct PQualAddrLast {
  static constexpr int v = 0;
};
template <class T>
struct PQualAddrLast<T, requires { &T::A::nope; }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PQualTypeAsExpr {
  static constexpr int v = 0;
};
template <class T>
struct PQualTypeAsExpr<T, requires { T::A::w; }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PQualTmplNnsLast {
  static constexpr int v = 0;
};
template <class T>
struct PQualTmplNnsLast<T, requires { T::template A<typename T::B>::v; }> {
  static constexpr int v = 1;
};

static_assert(PQualLast<D4, false>::v == 1);
static_assert(PQualCallLast<D4, false>::v == 1);
static_assert(PQualAddrLast<D4, false>::v == 1);
static_assert(PQualTypeAsExpr<D4, false>::v == 1);
static_assert(PQualTmplNnsLast<TAnoc, false>::v == 1);
