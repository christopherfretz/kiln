// A value argument that is instantiation-dependent
// Expected (clang 19 and 22, g++ 14 and 16): 1 4
extern "C" int printf(const char *, ...);
template <class...> using V = void;
struct A { int x; };
struct N {};  // no x: the substitution fails
template <int I> constexpr int c() { return I; }
template <class T, bool B = c<sizeof(V<decltype(T::x)> *)>() == 8> char f(int);
template <class T> int f(...);
int main() { printf("%d %d\n", (int)sizeof(f<A>(0)), (int)sizeof(f<N>(0))); }
