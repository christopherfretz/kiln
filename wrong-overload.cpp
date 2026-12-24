extern "C" int printf(const char *, ...);
struct Y { Y() = default; Y(int) {} };
struct Z { Y y; };
template <class T, class D> T f(const D &) { return 1; }
template <class T> T f(Z) { return 2; }
template <class T> int g(T) { Y y{}; return f<T>(Y{y}); }
int main() { printf("%d\n", g(0)); }
