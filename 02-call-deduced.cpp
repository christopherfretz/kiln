// A call with a deduced argument
// Expected (clang 19 and 22, g++ 14 and 16): 1 4
extern "C" int printf(const char *, ...);
template <class...> using V = void;
struct A { int x; };
struct N {};  // no x: the substitution fails
template <class T, class U> constexpr int c(U) { return 1; }
template <class T, bool B = c<V<decltype(T::x)>>(3) == 1> char f(int);
template <class T> int f(...);
int main() { printf("%d %d\n", (int)sizeof(f<A>(0)), (int)sizeof(f<N>(0))); }
