// The address of a noted reference as the argument of a call: the initializers
// are noted too, and each is folded with the address.
extern "C" int printf(const char *, ...);
constexpr int arr[2] = {3, 4};
const int &r = arr[1.0 / 0.0 > 0];
constexpr int g(const int *p) { return __builtin_constant_p(p - arr) ? int(p - arr) : -1; }
const int n = g(&r);
int m = n;
int h[2] = {g(&r), n};
struct S { int i; constexpr S(int j) : i(j) {} };
S s(g(&r));
S t[2] = {g(&r), S(n)};
int f() { static const int k = g(&r); return *&k * 10 + k; }
template <class T> int v = g(&r);
int main() { return n + *&n + m + h[0] + h[1] + s.i + t[0].i + t[1].i + f() + v<int>; }
