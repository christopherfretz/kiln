// WP-4245 §4, D1a, D9 & WP-4432: delegations to non-trivial alias templates
// (including nested aliases) commit linked `SubstKind::Alias` keys
// (`unaccounted=0`); concepts and default template arguments remain persisted
// on the key as unaccounted until their own key stages land; trivial targets
// (`void_t`, `type_identity_t`, `concept = true`, trivial defaults) are
// `linked-trivial` (`unaccounted=0`).
//@ written-refs: subst-account-delegations.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
template <class...> using void_t = void;
template <class T> using type_identity_t = T;
template <class T> using A1 = typename T::X;
template <class T> using AOuter = A1<T>;
template <class T> concept TrueC = true;
template <class T> concept HasX = requires { typename T::X; };
template <class U, class V = U> struct DTriv {
  using type = V;
};
template <class U, class V = typename U::X> struct DDep {
  using type = V;
};
struct S {
  using X = int;
};

template <class T, class = void> struct PTriv {
  static constexpr int v = 0;
};
template <class T>
struct PTriv<T, void_t<type_identity_t<typename T::X>>> {
  static constexpr int v = 1;
};

template <class T, class = int> struct PAlias {
  static constexpr int v = 0;
};
template <class T> struct PAlias<T, A1<T>> {
  static constexpr int v = 1;
};

template <class T, class = int> struct PNestedAlias {
  static constexpr int v = 0;
};
template <class T> struct PNestedAlias<T, AOuter<T>> {
  static constexpr int v = 1;
};

template <class T, bool = true> struct PConceptTriv {
  static constexpr int v = 0;
};
template <class T> struct PConceptTriv<T, TrueC<T>> {
  static constexpr int v = 1;
};

template <class T, bool = true> struct PConceptDep {
  static constexpr int v = 0;
};
template <class T> struct PConceptDep<T, HasX<T>> {
  static constexpr int v = 1;
};

template <class T, class = void> struct PDefTriv {
  static constexpr int v = 0;
};
template <class T> struct PDefTriv<T, void_t<typename DTriv<T>::type>> {
  static constexpr int v = 1;
};

template <class T, class = void> struct PDefDep {
  static constexpr int v = 0;
};
template <class T> struct PDefDep<T, void_t<typename DDep<T>::type>> {
  static constexpr int v = 1;
};

static_assert(PTriv<S>::v == 1);
static_assert(PAlias<S>::v == 1);
static_assert(PNestedAlias<S>::v == 1);
static_assert(PConceptTriv<S>::v == 1);
static_assert(PConceptDep<S>::v == 1);
static_assert(PDefTriv<S>::v == 1);
static_assert(PDefDep<S>::v == 1);
