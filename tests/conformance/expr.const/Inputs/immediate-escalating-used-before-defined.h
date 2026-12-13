consteval int sq(int x) { return x * x; }
extern int g;
template <int (*)(int)> struct Y {};
template <class T> constexpr int fwd(T);
inline Y<&fwd<int>> y;
