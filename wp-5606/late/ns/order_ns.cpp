namespace n {
constexpr int f(int);
extern const int v;
int rd(const int &r) { return r; }
int before = rd(v);
const int v = f(0);
constexpr int f(int) { return __builtin_is_constant_evaluated() ? 30 : 55; }
}
int main() { return n::before; }
