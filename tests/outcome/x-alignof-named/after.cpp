typedef int Wide __attribute__((aligned(32)));
extern int u; extern Wide u; namespace inner { using ::u; } extern int u;
unsigned long named() { return __alignof__(inner::u); }
unsigned long last() { return __alignof__(u); }
