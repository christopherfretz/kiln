extern int a; extern long b;
unsigned long size() { return sizeof(a); }
unsigned long size_of_type() { return sizeof(int); }
unsigned long align() { return alignof(int); }
