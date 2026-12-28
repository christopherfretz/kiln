constexpr int e();
struct G { int f = e(); };
struct W { static inline G a{}; };
constexpr int e() { return __builtin_is_constant_evaluated() ? 30 : 55; }
int main() { return W::a.f; }
