struct S { int a, b; };
template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)__builtin_offsetof(T, b))> { static constexpr int v = 1; };
inline int use() { return P<S>::v; }
