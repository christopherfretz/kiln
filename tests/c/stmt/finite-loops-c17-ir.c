// With `-ffinite-loops` a loop whose condition is constant must make progress
// too, unless its body is empty (clang
// `CodeGenOpts.FiniteLoops`, WP-6267).
//@ expect: ir
//@ std: c17
//@ args: -ffinite-loops
int g;
int counted(int n) { int s = 0; for (int i = 0; i < n; i++) s += i; return s; }
int with_while(int n) { while (n > 1) n /= 2; return n; }
int with_do(int n) { do n /= 2; while (n > 1); return n; }
void endless(void) { for (;;) g++; }
void constant(void) { while (1) g++; }
void empty(void) { for (;;); }
void empty_while(void) { while (1) {} }
void nothing_to_do(int n) { while (n); }
