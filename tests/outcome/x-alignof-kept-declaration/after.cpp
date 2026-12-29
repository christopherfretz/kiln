enum Code : int; extern Code x; alignas(4) extern Code x;
unsigned long use() { return __alignof__(x); }
