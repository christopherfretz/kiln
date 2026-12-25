// `operator()`, and what a called function converts its argument to, for a
// trait that calls. clang has no such trait.
constexpr int f();
#define LATE(T) __builtin_constant_p(f() + 0 * sizeof(T))
struct Call { template <class U, int = 1 / LATE(U)> int operator()(U) { return 0; } };
struct Convert { template <class U, int = 1 / LATE(U)> Convert(U) {} };
struct Other { int operator()(int) { return 0; } template <class U, int = 1 / LATE(U)> int g(U) { return 0; } };
template <class T> struct X { static int object, pointer, other; };
template <class T> int X<T>::object = __is_invocable(Call, T);
template <class T> int X<T>::pointer = __is_invocable(int (*)(Convert), T);
template <class T> int X<T>::other = __is_invocable(Other, T);
int r = X<int>::object + X<int>::pointer + X<int>::other;
constexpr int f() { return 7; }
int second = Call()(1) + (Convert(1), 0) + Other().g(1);
int main() { return r; }
