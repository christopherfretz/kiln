constexpr int e();
union U { int i = e(); float g; };
static U a{};
constexpr int e() { return __builtin_is_constant_evaluated() ? 30 : 55; }
int main() { return a.i; }
