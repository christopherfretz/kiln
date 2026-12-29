extern int a __attribute__((used));
unsigned long use() { return __alignof__(a); }
