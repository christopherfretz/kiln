consteval int line(int l = __builtin_LINE()) { return -l; }
int at(int a = line());
int use() { return at(); }
