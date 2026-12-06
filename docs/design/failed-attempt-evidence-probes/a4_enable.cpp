// enable_if whose condition's binding changes.
template<bool, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
struct X {
#ifdef PROOF
  static constexpr bool ok = true;
#else
  static constexpr bool ok = false;
#endif
};
template<class T> enable_if_t<T::ok, int> f(T);
long f(...);
static_assert(__is_same(decltype(f(X{})), long));
