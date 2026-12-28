// clang folds a noted reference inside __builtin_constant_p.
constexpr int a[2] = {3, 4};
const int &r = a[1.0 / 0.0 > 0];
int k = __builtin_constant_p(r);
int j = __builtin_constant_p(&r == &a[1]);
int l = __builtin_constant_p(&r - a);
int main() { return k + 2 * j + 4 * l; }
