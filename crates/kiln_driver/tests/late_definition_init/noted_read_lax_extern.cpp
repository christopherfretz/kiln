// `p` has external linkage: static data all the same, which a later fold reads.
int run() { return 9; }
struct P { int x, y; };
extern const P p = P{__builtin_is_constant_evaluated() ? run() : 5, 2};
int i = p.x;
int j = __builtin_constant_p(p.x) ? 1 : 2;
int main() { return i * 10 + j + p.y; }
