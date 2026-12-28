// Each default argument uses the one before it twice: `W<int>::n` is behind 8191 calls.
int run() { return 7; }
template <class T> struct W { static const int n; };
constexpr int f0(int a = 1) { return a & 1; }
constexpr int f1(int a = f0() + f0()) { return a & 1; }
constexpr int f2(int a = f1() + f1()) { return a & 1; }
constexpr int f3(int a = f2() + f2()) { return a & 1; }
constexpr int f4(int a = f3() + f3()) { return a & 1; }
constexpr int f5(int a = f4() + f4()) { return a & 1; }
constexpr int f6(int a = f5() + f5()) { return a & 1; }
constexpr int f7(int a = f6() + f6()) { return a & 1; }
constexpr int f8(int a = f7() + f7()) { return a & 1; }
constexpr int f9(int a = f8() + f8()) { return a & 1; }
constexpr int f10(int a = f9() + f9()) { return a & 1; }
constexpr int f11(int a = f10() + f10()) { return a & 1; }
constexpr int f12(int a = f11() + f11()) { return a & 1; }
constexpr int g(int a = W<int>::n + f12()) { return a; }
template <class T> struct X { static int m; };
template <class T> int X<T>::m = __builtin_constant_p(g()) ? 6 : run();
template int X<int>::m;
template <class T> const int W<T>::n = 4;
template int X<long>::m;
int a, b;
struct Early { Early() { a = X<int>::m; b = X<long>::m; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return a * 10 + b; }
