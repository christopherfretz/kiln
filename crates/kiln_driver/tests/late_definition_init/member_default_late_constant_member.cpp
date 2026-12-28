extern const int k;
constexpr int id(int x) { return __builtin_is_constant_evaluated() ? x : x + 25; }
struct G { int f = id(k); };
struct W { static inline G a{}; };
const int k = 30;
int main() { return W::a.f; }
