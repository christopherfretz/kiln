int ref() __attribute__((ifunc("absent")));
int use() { return ref(); }
