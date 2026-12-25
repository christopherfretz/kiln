// Behind a precompiled header that ends before `main`, what was formed in it
// counts for the variables that use it: the later uses form nothing.
constexpr int f();
#define LATE(T) __builtin_constant_p(f() + 0 * sizeof(T))
template <class U> char (&h(U, char (*)[LATE(U) + 1]))[3];
char (&h(...))[4];
struct S { template <class U> S(U, char (*)[LATE(U) + 1]) {} S(...) {} };
struct C { template <class U> C(U, char (*)[LATE(U) + 1]); };
template <class T> struct X { static int m, n, o; };
template <class T> int X<T>::m = sizeof(h(T(), (char (*)[1])0));
template <class T> int X<T>::n = __is_nothrow_constructible(S, T, char (*)[1]);
template <class T> int X<T>::o = __is_constructible(C, T, char (*)[1]);
int r = X<int>::m + X<int>::n + X<int>::o;
constexpr int f() { return 7; }
int second = sizeof(h(1, (char (*)[1])0)) + __is_constructible(S, int, char (*)[1]) + __is_constructible(C, int, char (*)[1]);
int main() { return r; }
