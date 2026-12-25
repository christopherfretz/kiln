// WP-5674: templates that name variable specializations without depending on
// their own parameters. `off`: never instantiated here or by the includer,
// apart from what holds the use. `on`: the same uses, instantiated by the
// includer, `lambda` by itself. A start counts in `started[kind][form]`.
#ifndef EXPORT
#define EXPORT
#endif
EXPORT inline int started[3][40];
EXPORT inline int start(int kind, int form) { ++started[kind][form]; return form; }
EXPORT template<int N> struct X { static int m; };
template<int N> int X<N>::m = start(0, N);
EXPORT template<int N> int v = start(1, N);
EXPORT template<int N> struct I { static inline int m = start(2, N); };
EXPORT struct Addresses { const int *member, *variable, *inline_member; };
#define SUM(N) (X<N>::m + v<N> + I<N>::m)
#define BIND(N) int &a = const_cast<int &>((const int &)X<N>::m); int &b = const_cast<int &>((const int &)v<N>); \
  int &c = const_cast<int &>((const int &)I<N>::m); return a + b + c
#define COPY(N) int a = X<N>::m; int b = v<N>; int c = I<N>::m; return a + b + c
EXPORT namespace off {
inline int lambda() { (void)[](auto) { return SUM(1); }; return 0; }
inline int discarded_lambda() { if constexpr (false) { [](auto) { return SUM(2); }; } return 0; }
inline auto global_lambda = [](auto) { return SUM(3); };
template<class U> int function() { return SUM(4); }
template<class U> struct Class { int member() { return SUM(5); } };
template<class U> struct ClassUsed { int member() { return SUM(6); } };
template<class U> struct Initializer { int data = SUM(7); };
template<class U> int local_class() { struct Q { int member() { return SUM(8); } }; return 0; }
template<class U> int discarded_local_class() { if constexpr (false) { struct Q { int member() { return SUM(9); } }; } return 0; }
template<class U> int nested_lambda() { [] { return SUM(10); }; return 0; }
struct Plain { template<class U> int member() { return SUM(11); } };
template<class U> int reference() { BIND(12); }
template<class U> auto address() { return Addresses{&X<13>::m, &v<13>, &I<13>::m}; }
template<class U> int copy() { COPY(14); }
}
EXPORT namespace on {
inline int lambda() { return [](auto) { return SUM(21); }(1); }
template<class U> int kept_lambda() { if constexpr (sizeof(U) == 4) { return [](auto) { return SUM(22); }(1); } return 0; }
inline auto global_lambda = [](auto) { return SUM(23); };
template<class U> int function() { return SUM(24); }
template<class U> struct Class { int member() { return SUM(25); } };
template<class U> struct ClassUsed { int member() { return SUM(26); } };
template<class U> struct Initializer { int data = SUM(27); };
template<class U> int local_class() { struct Q { int member() { return SUM(28); } }; return 0; }
template<class U> int kept_local_class() { if constexpr (sizeof(U) == 4) { struct Q { int member() { return SUM(29); } }; return Q().member(); } return 0; }
template<class U> int nested_lambda() { return [] { return SUM(30); }(); }
struct Plain { template<class U> int member() { return SUM(31); } };
template<class U> int reference() { BIND(32); }
template<class U> auto address() { return Addresses{&X<33>::m, &v<33>, &I<33>::m}; }
template<class U> int copy() { COPY(34); }
}
