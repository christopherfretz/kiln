template <int = 0> struct D0 {};
template <class T> constexpr int g(T *p) { return p->size; }
template <class T> constexpr auto h(T *q) -> decltype(q->size) { return 1; }
template <class T, template <decltype(h((T *)nullptr))> class TT = D0> constexpr int f(T *) { return 1; }
constexpr int f(...) { return 0; }
constexpr int b = f((int *)nullptr);
