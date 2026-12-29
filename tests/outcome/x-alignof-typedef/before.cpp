typedef int Wide __attribute__((aligned(16)));
extern Wide v; extern Wide u; namespace inner { using ::u; } extern int u; alignas(Wide) extern int w;
unsigned long type() { return alignof(Wide); }
unsigned long reference() { return alignof(Wide&); }
unsigned long expression(void* p) { return __alignof__(*(Wide*)p); }
unsigned long declared() { return __alignof__(v); }
unsigned long specifier() { return __alignof__(w); }
unsigned long found() { return __alignof__(inner::u); }
unsigned long same() { return sizeof(Wide) + sizeof(v) + alignof(int); }
