// What an arm of a conditional on `__builtin_constant_p` relies on is forgotten: the variable is constant.
// Not when something was noted before it.
enum E { A, B };
struct F { int v; constexpr F() : v(1) {} };
struct H { F f[2]; constexpr H() {} };
const double inf = 1.0 / 0.0;
const double two = 2.5;
const int five = (int)(E)5;
constexpr int ice() { return __builtin_is_constant_evaluated() ? 100 : 0; }
constexpr int e(int i) { return __builtin_constant_p(1) ? (int)(E)i : 0; }
constexpr int d(int i) { return __builtin_constant_p(1) ? 1.0 / i > 0 : 0; }
int zero = (__builtin_constant_p(1) ? 1.0 / 0.0 > 0 : 2) + ice();
double alone = __builtin_constant_p(1) ? 1.0 / 0.0 : 2;
int range = (__builtin_constant_p(1) ? (int)(E)5 : 2) + ice();
int before_e = (1.0 / 0.0 > 0) + e(5) + ice();
int after_e = e(5) + ice();
int before_d = (1.0 / 0.0 > 0) + d(0) + ice();
int after_d = d(0) + ice();
int enum_first = (int)(E)5 + (__builtin_constant_p(1) ? 1.0 / 0.0 > 0 : 2) + ice();
int array_after = (__builtin_constant_p(1) ? 1.0 / 0.0 > 0 : 2) + H().f[1].v + ice();
int array_noted = (__builtin_constant_p(1) ? (int)(E)5 : 2) + H().f[1].v + (1.0 / 0.0 > 0) + ice();
int read_inf = (__builtin_constant_p(1) ? inf > 0 : 0) + H().f[1].v + (1.0 / 0.0 > 0) + ice();
int read_two = (__builtin_constant_p(1) ? two > 0 : 0) + H().f[1].v + (1.0 / 0.0 > 0) + ice();
int read_five = (__builtin_constant_p(1) ? five : 0) + H().f[1].v + (1.0 / 0.0 > 0) + ice();
int main() {
  return (zero + (alone > 0) + range + before_e + after_e + before_d + after_d + enum_first + array_after + array_noted +
          read_inf + read_two + read_five) % 251;
}
