#ifndef ADL_OWN_CONTEXT_SHARED_H
#define ADL_OWN_CONTEXT_SHARED_H
namespace n {
struct S { int v; };
inline int g(S &) { return 3; }
int h(S &);
inline int h(S &) { return 3; }
template <class T> int t(T &) { return 3; }
inline int operator+(S &, int) { return 3; }
template <class T> struct B;
template <class T> int g(B<T> &);
template <class T> struct B { friend int g<>(B &); int v; };
template <class T> int g(B<T> &) { return 3; }
}
#endif
