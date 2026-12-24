// clang 19 does not note the enumeration value: the array comes before what it notes.
enum E { A, B };
constexpr int ice() { return __builtin_is_constant_evaluated() ? 100 : 0; }
struct F { int v; constexpr F() : v(1) {} };
struct H { F f[2]; constexpr H() {} };
const int five = (int)(E)5;
int x = (int)(E)5 + H().f[1].v + (1.0 / 0.0 > 0);
int y = five + H().f[1].v + (1.0 / 0.0 > 0) + ice();
int z = five + ice();
int main() { return x + y + z; }
