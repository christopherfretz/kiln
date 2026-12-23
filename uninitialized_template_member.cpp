extern "C" int printf(const char *, ...);
template <class T> struct V { static const int n; };
template <class T> struct X { static int m; };
template <class T> int X<T>::m = V<int>::n;
template int X<int>::m;
template <class T> const int V<T>::n = 5;
template int X<long>::m;
void show(const char *when) { printf("%s %d %d ", when, X<int>::m, X<long>::m); }
struct Early { Early() { show("start"); } };
__attribute__((init_priority(101))) Early early;
int main() { show("main"); }
