// Extent accounting controls (WP-5026): shapes that must remain complete
// (`unaccounted=0`): pure member typedefs, a base-clause key holding its own
// unproven operand (`Bc<T>::value` reads `Bc<T>`, whose base clause
// charges, WP-5834), non-dependent default argument, non-templated and non-dependent-
// bodied deduced-return callees, `static_assert` with an unproven form in a
// class body, a fixed exception specification via `&X<T>::f`, and a `_v`
// variable template read with the class's own arguments in a member typedef.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-controls.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };

// 1. Pure member typedefs.
template <class T> struct PureTd {
  using type = T *;
  using same = IC<bool, __is_same(T, int)>;
};
template <class T> using AliasPureTd = typename PureTd<T>::type;
template <class T, bool V = PureTd<T>::same::value> struct DefPureTd {
  static constexpr bool value = V;
};

// 2. BaseClause holds its own unproven operand: a reader of `Bc<T>::value`
// delegates to `base-clause:Bc<int>` (charged) and reads that class (WP-5834).
template <class T> struct Bc : IC<bool, noexcept(W<T>())> {};
template <class T, bool V = Bc<T>::value> struct DefBcReader {
  static constexpr bool value = V;
};

// 3. Non-dependent default argument on a template function.
template <class T> constexpr int nondep_default(int x = 7) { return x; }
template <class T, int V = nondep_default<T>()> struct DefNonDepDefault {
  static constexpr int value = V;
};

// 4. Non-templated and non-dependent-bodied callees with deduced return types.
auto plain_deduced() { return IC<int, 3>{}; }
template <class T> auto nondep_body_deduced(T) { return IC<int, 5>{}; }
template <class T, int V = decltype(plain_deduced())::value> struct DefPlainDeduced {
  static constexpr int value = V;
};
template <class T, int V = decltype(nondep_body_deduced(T{}))::value> struct DefNonDepBody {
  static constexpr int value = V;
};

// 5. `static_assert` with an unproven form in a class body produces no value.
template <class T> struct WithStaticAssert {
  static_assert(noexcept(W<T>()) || !noexcept(W<T>()));
  using type = T;
};
template <class T> using AliasStaticAssert = typename WithStaticAssert<T>::type;
template <class T, bool V = __is_same(typename WithStaticAssert<T>::type, int)>
struct DefStaticAssert {
  static constexpr bool value = V;
};

// 6. Fixed exception specification through `&X<T>::f`.
template <class T> struct FixedExc {
  void f() noexcept;
  void g();
};
template <class T> using AliasFixedExc = decltype(&FixedExc<T>::f);
template <class T> using AliasNoExc = decltype(&FixedExc<T>::g);

// 7. A `_v` variable template read with the class's own arguments in a member typedef.
template <class T> constexpr bool is_integral_v = __is_integral(T);
template <class T> struct OwnVHolder {
  using type = IC<bool, is_integral_v<T>>;
};
template <class T> using AliasOwnV = typename OwnVHolder<T>::type;
template <class T, bool V = OwnVHolder<T>::type::value> struct DefOwnV {
  static constexpr bool value = V;
};

static_assert(__is_same(AliasPureTd<int>, int *));
static_assert(DefPureTd<int>::value && !DefPureTd<long>::value);
static_assert(DefBcReader<int>::value && !DefBcReader<long>::value);
static_assert(DefNonDepDefault<int>::value == 7 && DefNonDepDefault<long>::value == 7);
static_assert(DefPlainDeduced<int>::value == 3 && DefPlainDeduced<long>::value == 3);
static_assert(DefNonDepBody<int>::value == 5 && DefNonDepBody<long>::value == 5);
static_assert(__is_same(AliasStaticAssert<int>, int) && __is_same(AliasStaticAssert<long>, long));
static_assert(DefStaticAssert<int>::value && !DefStaticAssert<long>::value);
static_assert(__is_same(AliasFixedExc<int>, void (FixedExc<int>::*)() noexcept));
static_assert(__is_same(AliasNoExc<int>, void (FixedExc<int>::*)()));
static_assert(AliasOwnV<int>::value && !AliasOwnV<double>::value);
static_assert(DefOwnV<int>::value && !DefOwnV<double>::value);
