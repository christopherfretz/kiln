struct S { int a; int b[4]; };
int block(int v) { return ({ int t = v; t + 1; }); }
unsigned long offset() { return __builtin_offsetof(S, a); }
unsigned long computed(int i) { return __builtin_offsetof(S, b[i]); }
int builtin(unsigned v) { return __builtin_ctz(v); }
int atomic(int* p) { return __atomic_load_n(p, __ATOMIC_ACQUIRE); }
int exchange(int* p) { return __atomic_exchange_n(p, 1, __ATOMIC_SEQ_CST); }
void* label() { a: b: return &&a; }
int literal() { return ((S){1}).a; }
int select() { return _Generic(1, int: 2, long: 3); }
int same(int* p) { return __atomic_fetch_add(p, 1, __ATOMIC_RELAXED) + __builtin_popcount(3); }
