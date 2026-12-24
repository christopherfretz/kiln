// WP-5891. The evaluation at the declaration reaches the depth limit: `v` is not constant. Its
// start-up code, made at the end of the unit, sees `late` defined and answers otherwise. `shallow`
// is below the limit and right.
constexpr int late(int);
constexpr int f(int n) { return n ? f(n - 1) + 1 : 0; }
int v = __builtin_constant_p(late(1)) ? 1 : f(600);
int shallow = __builtin_constant_p(late(1)) ? 1 : f(6);
constexpr int late(int i) { return i; }
int main() { return shallow == 6 && v == 600 ? 6 : v; }
