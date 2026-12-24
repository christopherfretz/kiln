// A concept (C++20); the counter reads reached=1 lost=0
// Expected (clang 19 and 22, g++ 14 and 16): 1 0
extern "C" int printf(const char *, ...);
template <class...> using V = void;
struct A { int x; };
struct N {};  // no x: the substitution fails
template <class T> int g();
template <class T> concept C = requires { g<V<decltype(T::x)>>(); };
int main() { printf("%d %d\n", C<A>, C<N>); }
