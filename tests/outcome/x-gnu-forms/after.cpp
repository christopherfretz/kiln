struct S { int a; int b[4]; };
int block(int v) { return ({ int t = v; t + 2; }); }
unsigned long offset() { return __builtin_offsetof(S, b); }
unsigned long computed(int i) { return __builtin_offsetof(S, b[i + 1]); }
int builtin(unsigned v) { return __builtin_clz(v); }
int atomic(int* p) { return __atomic_load_n(p, __ATOMIC_RELAXED); }
int exchange(int* p) { return __atomic_fetch_add(p, 1, __ATOMIC_SEQ_CST); }
void* label() { a: b: return &&b; }
int literal() { return ((S){2}).a; }
int select() { return _Generic(1, int: 4, long: 3); }
int same(int* p) { return __atomic_fetch_add(p, 1, __ATOMIC_RELAXED) + __builtin_popcount(3); }
