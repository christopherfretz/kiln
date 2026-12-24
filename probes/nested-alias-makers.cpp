template <class T, class U> struct same { static constexpr bool value = false; };
template <class T> struct same<T, T> { static constexpr bool value = true; };
struct fals { static constexpr bool value = false; };
template <bool> struct OrImpl;
template <> struct OrImpl<true> {
  template <class R, class F, class... Rest>
  using Result = typename OrImpl<!bool(F::value) && sizeof...(Rest) != 0>::template Result<F, Rest...>;
};
template <> struct OrImpl<false> { template <class R, class...> using Result = R; };
template <class... A> using Or = typename OrImpl<sizeof...(A) != 0>::template Result<fals, A...>;
template <class T, class... U> using any_of = Or<same<T, U>...>;
template <class T> using spec = any_of<T, char, int, long>;
template <bool B, class T = int> struct en {}; template <class T> struct en<true, T> { using type = T; };
template <class T, typename en<spec<T>::value, int>::type = 0> void f(T) {}
template <class T, typename en<!spec<T>::value, int>::type = 0> void f(T) {}
template <class T, typename en<spec<T>::value, int>::type = 0> void g(T) {}
template <class T, typename en<!spec<T>::value, int>::type = 0> void g(T) {}
void u() { f(1); f(1.0); g(1); g(1.0); }
