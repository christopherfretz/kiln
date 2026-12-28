// A reference that is noted, bound to an array element.
extern constexpr int arr[3] = {3, 4, 50};
constexpr const int &pick(double x) { return arr[x / 0.0 > 0]; }
const int &r = pick(1);
int strict = __builtin_constant_p(r) ? 10 : 20;
int fold = r + 1;
int ar[__builtin_constant_p(r + 1) ? 1 : 2];
int fold2 = r + 2;
int region = __builtin_constant_p(r > 1) ? r + 5 : 7;
int fold3 = (1.0 / 0.0 > 0) + r;
const bool same = &r == &arr[1];
int b2[__builtin_constant_p(&r == &arr[1]) ? 1 : 2];
int after = r;
int main() { return strict + fold + fold2 + region + fold3 + same + after + sizeof ar / 4 + 10 * sizeof b2 / 4; }
