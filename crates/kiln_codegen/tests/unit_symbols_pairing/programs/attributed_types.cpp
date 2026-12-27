// Attributes of a function's type, of its parameters and of a lambda.
typedef void (__attribute__((sysv_abi)) *PF)(int);
typedef void (*PE)(int* p __attribute__((noescape)));
typedef void F(int*) __attribute__((nothrow));
#if defined(__GNUC__) && !defined(__clang__)
#define _Nonnull
#endif
__attribute__((nothrow)) void f(int) {}
template <class T> void t(T) {}
template <class T> static void st(T) {}
void g(F*) {}
void h(PE) {}
void n(int* _Nonnull) {}
template <class T> int call(T c) { return c(1); }
inline int l() { return call([](int x) __attribute__((annotate("a"))) { return x; }); }
int use() { t((PF)0); t(f); st((PF)0); st(f); st((F*)0); st((PE)0); return l(); }
