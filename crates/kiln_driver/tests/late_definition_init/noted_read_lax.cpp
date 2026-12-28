// `p` folds only outside a constant context; a later fold reads it all the same, `__builtin_constant_p` too.
int run() { return 9; }
struct P { int x, y; };
const P p = P{__builtin_is_constant_evaluated() ? run() : 5, 2};
int i = p.x;
int j = __builtin_constant_p(p.x) ? 1 : 2;
int main() { return i * 10 + j + p.y; }
