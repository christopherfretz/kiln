// A call through the address of a member function template-id
extern "C" int printf(const char *, ...);
template <class...> using V = void;
struct A { int x; };
struct N {};  // no x: the substitution fails
struct Q { template <class U> int m() { return 1; } };
template <class T, int I = sizeof((Q{}.*(&Q::m<V<decltype(T::x)>>))())> char f(int);
template <class T> int f(...);
int main() { printf("%d %d\n", (int)sizeof(f<A>(0)), (int)sizeof(f<N>(0))); }
