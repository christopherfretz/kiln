enum Code : int; extern Code x;
unsigned long use() { return __alignof__(x); }
