extern "C" int printf(const char *, ...);
extern const int v;
template <class T> struct X { static const int m; };
template <class T> const int X<T>::m = v + 1;
template <class T> constexpr int f() { return __builtin_constant_p(X<T>::m) ? 1 : 4; }
constexpr int v = f<int>();
template const int X<long>::m;
void show(const char *when) { printf("%s %d %d ", when, (int)(X<int>::m), (int)(X<long>::m)); }
struct Early { Early() { show("start"); } };
__attribute__((init_priority(101))) Early early;
int main() { show("main"); }
