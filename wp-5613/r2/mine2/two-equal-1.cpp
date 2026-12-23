namespace N { struct S;  }
extern N::S *s;
template <class T> constexpr auto f(T *t) -> decltype([](auto *p) -> decltype(p->nope) { return 1; }(t)) { return 1; }
constexpr int f(...) { return 0; }
template <class T> constexpr auto h(T *p) -> decltype(p->nope) { return 1; }
constexpr int h(...) { return 0; }
inline int early() { return f(s) + h(s); }
namespace N { struct Other { int nope; }; }
inline int late() { return f(s) + h(s); }
