// __builtin_constant_p of the address such a reference has.
extern constexpr int arr[3] = {3, 4, 50};
constexpr const int &pick(double x) { return arr[x / 0.0 > 0]; }
const int &r = pick(1);
int a = __builtin_constant_p(r);
int b = __builtin_constant_p(&r == &arr[1]);
int c = __builtin_constant_p(&r == &arr[1]) ? 1 : 2;
constexpr int d = __builtin_constant_p(&r == &arr[1]) ? 1 : 2;
int f() { return __builtin_constant_p(r) * 100 + __builtin_constant_p(&r - arr) * 10 + d; }
enum { e = __builtin_constant_p(&r - arr) ? 1 : 2 };
constexpr int g(const int *p) { return __builtin_constant_p(p - arr) ? int(p - arr) : -1; }
int h = g(&r);
int main() { return a + b * 2 + c * 4 + d * 16 + f() + e * 3 + h; }
