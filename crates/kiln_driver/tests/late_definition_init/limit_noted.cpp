// The first evaluation runs into the evaluator's limit after a note, the fold outside a constant context does not.
extern const int k;
constexpr int ice() { return __builtin_is_constant_evaluated() ? 100 : 0; }
constexpr int spin(int n) { int r = 0; for (int i = 0; i < n; ++i) r ^= i; return r & 0; }
int v = spin(__builtin_constant_p(k) ? 10 : 3000000) + (1.0 / 0.0 > 0) + ice();
const int k = 3;
int main() { return v; }
