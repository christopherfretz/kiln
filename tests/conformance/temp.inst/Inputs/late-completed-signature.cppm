export module late;
export template <int N> constexpr int f() { return N; }
export template <class T> struct X;
export using XC = X<char>;
export template <class T> struct X {
  static int m(char (*)[char{f<sizeof(T) * 50>()}]) { return 1; }
  char (*p)[char{f<sizeof(T) * 50>()}];
};
export inline int r = XC::m(nullptr);
