int ref() __attribute__((alias("absent")));
int use() { return ref(); }
