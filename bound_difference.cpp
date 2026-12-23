extern "C" int printf(const char *, ...);
extern const int a[];
constexpr int minus(const int *p, const int *q) { return (int)(p - q) + 4; }
template <class T> struct X { static int m; };
template <class T> int X<T>::m = minus(&a[1], a);
template int X<int>::m;
const int a[2] = {4, 5};
template int X<long>::m;
void show(const char *when) { printf("%s %d %d ", when, (int)(X<int>::m), (int)(X<long>::m)); }
struct Early { Early() { show("start"); } };
__attribute__((init_priority(101))) Early early;
int main() { show("main"); }
