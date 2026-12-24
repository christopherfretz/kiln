// The address of a function template-id, compared (no target type)
// Expected (clang 19 and 22, g++ 14 and 16): 1 4. Kiln rejects it: "reference to overloaded function could not be resolved"
extern "C" int printf(const char *, ...);
template <class...> using V = void;
struct A { int x; };
struct N {};  // no x: the substitution fails
template <class T> int g();
template <class T, bool B = (&g<V<decltype(T::x)>> != nullptr)> char f(int);
template <class T> int f(...);
int main() { printf("%d %d\n", (int)sizeof(f<A>(0)), (int)sizeof(f<N>(0))); }
