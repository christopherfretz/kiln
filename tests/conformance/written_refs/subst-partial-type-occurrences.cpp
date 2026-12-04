// Each written occurrence of the same dependent type in a partial
// specialization's template argument list receives its own keyed row.
// A use of the same type in the body has a separate specialization row.
//@ std: c++26
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-partial-type-occurrences.refs
template <class...> using void_t = void;
struct S { using X = int; };
struct Other { using X = int; };
struct Missing {};

template <class T, class = void, class = void> struct PS {
  static constexpr bool matched = false;
};
template <class T> struct PS<T, void_t<typename T::X>, void_t<typename T::X>> {
  static constexpr bool matched = true;
};
static_assert(PS<S>::matched && PS<Other>::matched && !PS<Missing>::matched);

template <class T, class = void> struct HS {};
template <class T> struct HS<T, void_t<typename T::X>> {
  using Result = typename T::X;
};
static_assert(__is_same(HS<S>::Result, int));

template <class T, class = void, class = void, class = void> struct TS {};
template <class T>
struct TS<T, void_t<typename T::X>, void_t<typename T::X>, void_t<typename T::X>> {
  static constexpr bool matched = true;
};
static_assert(TS<S>::matched);

template <class T, class = void> constexpr bool pv = false;
template <class T> constexpr bool pv<T, void_t<typename T::X>> = true;
static_assert(pv<S> && !pv<Missing>);

// One occurrence is substituted inside an expression's own source scope.
template<class T, int = sizeof(int), class = void> struct ExprFirst {};
template<class T>
struct ExprFirst<T, sizeof(typename T::X), void_t<typename T::X>> {
  static constexpr bool matched = true;
};

template<class T, class = void, int = sizeof(int)> struct TypeFirst {};
template<class T>
struct TypeFirst<T, void_t<typename T::X>, sizeof(typename T::X)> {
  static constexpr bool matched = true;
};

static_assert(ExprFirst<S>::matched);
static_assert(TypeFirst<S>::matched);
