extern int a; extern long b;
unsigned long size() { return sizeof(b); }
unsigned long size_of_type() { return sizeof(long); }
unsigned long align() { return alignof(long); }
