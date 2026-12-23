extern "C" int printf(const char*, ...);
constexpr int f(int);
template <class T> auto t() { static const int & v = f(0); return v; }
int a = t<int>();
int early() { return t<int>(); }
constexpr int f(int) { return __builtin_is_constant_evaluated() ? 30 : 55; }
template auto t<long>();
int main() { printf("t<int> %d t<long> %d\n", early(), t<long>()); }
