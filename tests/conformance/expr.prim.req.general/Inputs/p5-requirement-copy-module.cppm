export module copies;
export struct Y { char c[1]; };
export struct Z { char c[2]; };
export template <bool B> struct V { static constexpr bool v = B; };
export template <class O> struct M {
  template <class T> using A = V<requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }>;
};
export template <class T> int h(typename M<Y>::template A<T> *) { return 1; }
export template <class O> struct Mem {
  static constexpr int s = sizeof(O);
  template <class T> using A = V<requires { requires sizeof(T) == 2; requires s == 1; }>;
};
export template <class T> int m(typename Mem<Y>::template A<T> *) { return 1; }
export inline int from_mem() { return m<Z>((V<true> *)nullptr); }
export inline int from_y() { return h<Z>((V<true> *)nullptr); }
