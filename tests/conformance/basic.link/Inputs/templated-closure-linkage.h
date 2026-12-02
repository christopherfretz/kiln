// Shared by ../templated-closure-linkage-two-units-run.cpp and
// templated-closure-linkage-other.cpp.
template <class F> auto g(F f) { return f(); }
template <class T> struct TC { void *m = g([] { static int s; return (void *)&s; }); };
struct DA { static void *f(void *x = g([] { static int s; return (void *)&s; })); };
template <class T> int ilv = 0;
template <class T> __attribute__((internal_linkage)) int ilv<T *> = 0;
template <class T> auto vt = [] { return T::value; };
struct VM { template <class T> static inline auto v = [] { return T::value * 10; }; };
#define SHARED &ilv<int *>, TC<int>{}.m, DA::f()
