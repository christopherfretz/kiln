// The same where an integral constant is required.
extern constexpr int arr[3] = {3, 4, 50};
constexpr const int &pick(double x) { return arr[x / 0.0 > 0]; }
const int &r = pick(1);
int a1[(&r - arr) + 1 > 0 ? 3 : 4];
struct S { int x : __builtin_constant_p(&r - arr) ? 3 : 4; };
template <int N> struct T { static constexpr int v = N; };
int k = T<__builtin_constant_p(&r - arr) ? 1 : 2>::v;
constexpr bool q = __builtin_constant_p(&r == arr);
int main() { return sizeof a1 / 4 + k + q; }
