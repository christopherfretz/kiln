extern int a; alignas(16) extern int a; extern int b;
struct Wide { alignas(8) int m; int n; };
alignas(8) extern int c;
extern int d; alignas(16) extern int d;
extern int e; namespace inner { using ::e; } alignas(16) extern int e; namespace outer { using ::e; }
alignas(8) extern int i; extern int i;
unsigned long variable() { return sizeof(b) + __alignof__(b); }
unsigned long member(Wide* s) { return __alignof__(s->m); }
unsigned long same_name() { return __alignof__(c); }
unsigned long seen() { return __alignof__(d); }
unsigned long used() { return __alignof__(outer::e); }
unsigned long standard() { return alignof(b); }
unsigned long extension() { return __alignof__(__extension__ (b)); }
unsigned long selected() { return __alignof__(_Generic(1, int: b, long: a)); }
unsigned long parameter(__attribute__((aligned(8))) int p) { return __alignof__(p); }
unsigned long local() { alignas(8) int v; return __alignof__(v); }
unsigned long inherited() { return __alignof__(i); }
unsigned long same(__attribute__((aligned(16))) int p) { alignas(32) int v; return __alignof__(p) + __alignof__(v) + __alignof__(a); }
