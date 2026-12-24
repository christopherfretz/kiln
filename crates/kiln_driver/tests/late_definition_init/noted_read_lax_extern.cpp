// `p` has external linkage: start-up here, static data in clang. A later fold reads it all the same.
int run() { return 9; }
struct P { int x, y; };
extern const P p = P{__builtin_is_constant_evaluated() ? run() : 5, 2};
int i = p.x;
int j = __builtin_constant_p(p.x) ? 1 : 2;
int main() { return i * 10 + j + p.y; }
