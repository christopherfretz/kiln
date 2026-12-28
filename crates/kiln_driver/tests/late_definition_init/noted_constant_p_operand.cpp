// The operand has a side effect: 0. It has none and is not constant: 0, too, in a constant context only.
extern int n, a, b, c, d;
int seen = [] { int volatile *p = &a, *q = &b, *r = &c, *s = &d; return *p * 27 + *q * 9 + *r * 3 + *s; }();
int a = (1.0 / 0.0 > 0) + __builtin_constant_p(n++);
int b = (1.0 / 0.0 > 0) + __builtin_constant_p(n);
int c = (1.0 / 0.0 > 0) + __builtin_constant_p(n = 3);
int d = (1.0 / 0.0 > 0) + __builtin_constant_p(4);
int n = 1;
int main() { return seen; }
