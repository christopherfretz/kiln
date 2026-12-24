// The arguments of a partial specialization
// Expected (clang 19 and 22, g++ 14 and 16): 2 1
extern "C" int printf(const char *, ...);
template <class...> using V = void;
struct A { int x; };
struct N {};  // no x: the substitution fails
template <class T> int g();
template <class T, class = void> struct S { static constexpr int v = 1; };
template <class T> struct S<T, V<decltype(g<V<decltype(T::x)>>())>> { static constexpr int v = 2; };
int main() { printf("%d %d\n", S<A>::v, S<N>::v); }
