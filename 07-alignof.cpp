// alignof the type of a call
// Expected (clang 19 and 22, g++ 14 and 16): 1 4
extern "C" int printf(const char *, ...);
template <class...> using V = void;
struct A { int x; };
struct N {};  // no x: the substitution fails
template <class T> int g();
template <class T, bool B = alignof(decltype(g<V<decltype(T::x)>>())) == 4> char f(int);
template <class T> int f(...);
int main() { printf("%d %d\n", (int)sizeof(f<A>(0)), (int)sizeof(f<N>(0))); }
