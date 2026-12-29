extern int a; alignas(16) extern int a; extern int b;
struct Wide { alignas(16) int m; int n; };
alignas(16) extern int c;
extern int d;
extern int e; namespace inner { using ::e; } alignas(16) extern int e; namespace outer { using ::e; }
alignas(16) extern int i; extern int i;
unsigned long variable() { return sizeof(a) + __alignof__(a); }
unsigned long member(Wide* s) { return __alignof__(s->m); }
unsigned long same_name() { return __alignof__(c); }
unsigned long seen() { return __alignof__(d); }
alignas(16) extern int d;
unsigned long used() { return __alignof__(inner::e); }
unsigned long standard() { return alignof(a); }
unsigned long extension() { return __alignof__(__extension__ (a)); }
unsigned long selected() { return __alignof__(_Generic(1, int: a, long: b)); }
unsigned long parameter(__attribute__((aligned(16))) int p) { return __alignof__(p); }
unsigned long local() { alignas(16) int v; return __alignof__(v); }
unsigned long inherited() { return __alignof__(i); }
unsigned long same(__attribute__((aligned(16))) int p) { alignas(32) int v; return __alignof__(p) + __alignof__(v) + __alignof__(a); }
