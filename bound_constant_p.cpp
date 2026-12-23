extern "C" int printf(const char *, ...);
extern const int a[];

template <class T> struct X { static int m; };
template <class T> int X<T>::m = __builtin_constant_p(&a[1] - a) ? 5 : 6;
template int X<int>::m;
const int a[2] = {4, 5};
template int X<long>::m;
void show(const char *when) { printf("%s %d %d ", when, (int)(X<int>::m), (int)(X<long>::m)); }
struct Early { Early() { show("start"); } };
__attribute__((init_priority(101))) Early early;
int main() { show("main"); }
