export module late_bound;
export struct M { template<class T> static T a[]; template<class T> static const T n; };
export inline int early() { return M::a<int>[0] + M::n<int>; }
template<class T> T M::a[3] = {1};
template<class T> const T M::n = 5;
// Constants, types and bodies that hold the bound of the later definition.
export inline constexpr unsigned long bound = sizeof(M::a<int>) / sizeof(int);
export inline constexpr int value = M::n<int>;
export template<class T> constexpr unsigned long bound_of = sizeof(M::a<T>) / sizeof(T);
export inline constexpr unsigned long through = bound_of<int>;
export template<unsigned long N> struct Box { static constexpr unsigned long size = N; };
export using Boxed = Box<sizeof(M::a<int>) / sizeof(int)>;
export struct Holds { int f[sizeof(M::a<int>) / sizeof(int)]; };
export inline int body() { return sizeof(M::a<int>) / sizeof(int); }
export inline int visits() { int n = 0; for (int &x : M::a<int>) { (void)x; ++n; } return n; }
export inline int branch() { if constexpr (sizeof(M::a<int>) == 3 * sizeof(int)) return 3; else return 0; }
