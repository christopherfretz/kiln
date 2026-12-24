template <class...> using void_t = void;
template <class T> struct C {
  template <class U, class = void> struct X { static constexpr int v = 0; };
  template <class U> struct X<U, void_t<typename U::t>> { static constexpr int v = 1; };
};
template <class T, class U> constexpr int all = C<T>::template X<U>::v;
inline int x = all<int, int>;
