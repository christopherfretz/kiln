export module bcs;
export template <int N> constexpr int f() { return N; }
export template <class T> auto g(int) -> decltype(char{f<sizeof(T)>()}, 1) { return 1; }
export template <class T> int g(long) { return 2; }
export inline int r = g<int>(0);

export template <class T> auto h(int) -> decltype(char{f<sizeof(T) * 100>()}, 1) { return 1; }
export template <class T> int h(long) { return 2; }
export inline int rh = h<char>(0);

export template <class T> auto in(int) -> decltype(char{f<sizeof(T)>()}, (char *)0) { return 0; }
export template <class T> int *in(long) { return 0; }
export template <class T> auto out(int) -> decltype(in<T>(0)) { return 0; }
export inline auto ro = out<int>(0);

export template <class T> auto in2(int) -> decltype(char{f<sizeof(T) * 100>()}, (char *)0) { return 0; }
export template <class T> int *in2(long) { return 0; }
export template <class T> auto out2(int) -> decltype(in2<T>(0)) { return 0; }
export inline auto ro2 = out2<int>(0);

export template <class T> struct G { char (*p)[char{f<sizeof(T) * 50>()}]; };
export inline int rg = sizeof(*G<char>{}.p);

export template <class T> auto only(int) -> decltype(char{f<sizeof(T) * 100>()}, 1) { return 1; }
export inline int ronly = only<char>(0);
