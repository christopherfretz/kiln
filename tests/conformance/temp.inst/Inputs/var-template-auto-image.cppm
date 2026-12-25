// An interface that has a declaration image: it instantiates static data members
// with a deduced type, and no such variable template.
export module auto_image;
extern "C" int printf(const char *, ...);
export int e(int i) { return printf("%d ", i), i; }
export template <class T> struct V { static inline auto v = e(1); static inline int o = e(3); };
export template <class T> struct U {
  static inline auto c = V<T>::v + 1;
  static inline auto d = U<T>::c + 1;
  static inline int h = V<T>::o + 2;
};
export inline int deduced() { return U<int>::d; }
export inline int written() { return U<char>::h; }
export template <class T> inline auto a = e(7);
export template <class T> inline auto b = a<T> + 1;
export template <class T> inline auto x = b<T> + U<T>::d;
