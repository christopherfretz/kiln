// A member template of a class template
// Expected (clang 19 and 22, g++ 14 and 16): 1 4
extern "C" int printf(const char *, ...);
template <class...> using V = void;
struct A { int x; };
struct N {};  // no x: the substitution fails
template <class T> int g();
template <class U> struct W {
  template <class T, bool B = sizeof(g<V<decltype(T::x)>>()) == 4> static char f(int);
  template <class T> static int f(...);
};
int main() { printf("%d %d\n", (int)sizeof(W<int>::f<A>(0)), (int)sizeof(W<int>::f<N>(0))); }
