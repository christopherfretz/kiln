template <class T> T dv();
struct S { int size; };
template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)([](auto *p) -> decltype(p->size) { return 0; }(dv<T *>())))> { static constexpr int v = 1; };
inline int use() { return P<int>::v; }
