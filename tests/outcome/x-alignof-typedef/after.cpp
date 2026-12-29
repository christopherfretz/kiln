typedef int Wide __attribute__((aligned(32)));
extern Wide v; alignas(Wide) extern int w;
unsigned long type() { return alignof(Wide); }
unsigned long expression(void* p) { return __alignof__(*(Wide*)p); }
unsigned long declared() { return __alignof__(v); }
unsigned long specifier() { return __alignof__(w); }
unsigned long same() { return sizeof(Wide) + sizeof(v) + alignof(int); }
