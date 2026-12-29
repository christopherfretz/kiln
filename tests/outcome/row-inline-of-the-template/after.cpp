template <class T> constexpr int f(T) { return 1; }
template int f(int);
template <class T> inline constexpr int f(T);
