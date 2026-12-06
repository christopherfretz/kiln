// A failed alias substitution commits its unresolved lookup as a Failed key.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-alias-enable.refs

template<bool B, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;

struct X {
#ifdef PROOF
  static constexpr bool ok = true;
#else
  static constexpr bool ok = false;
#endif
};

template<class T> enable_if_t<T::ok, int> pick(T) { return 1; }
long pick(...) { return 0; }

template<class T> concept HasPick = requires { typename enable_if_t<T::ok, int>; };

int use() { return pick(X{}); }
#ifdef PROOF
static_assert(HasPick<X>);
static_assert(__is_same(decltype(pick(X{})), int));
#else
static_assert(!HasPick<X>);
static_assert(__is_same(decltype(pick(X{})), long));
#endif
