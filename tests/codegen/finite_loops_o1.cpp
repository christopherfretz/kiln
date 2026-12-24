// `-ffinite-loops`: C++'s rule for `mustprogress`, which it has without the option too,
// optimizing (WP-6267).
//@ args: -ffinite-loops -O1 -Xclang -disable-llvm-passes
int g;
int counted(int n) { int s = 0; for (int i = 0; i < n; i++) s += i; return s; }
int with_while(int n) { while (n > 1) n /= 2; return n; }
int with_do(int n) { do n /= 2; while (n > 1); return n; }
void endless() { for (;;) g++; }
void constant() { while (1) g++; }
void empty() { for (;;); }
void empty_while() { while (1) {} }
void nothing_to_do(int n) { while (n); }
int ranged() { int a[3] = {1, 2, 3}, s = 0; for (int i : a) s += i; return s; }
struct S { int v; S(); };
S *array(int n) { return new S[n]; }
int inlined(int n) { return with_while(n) + with_do(n); }
