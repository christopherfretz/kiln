consteval int id(int v) { return v; }
consteval int line(int l = __builtin_LINE()) { return l; }
int put(int a = id(2));
int at(int a = line());
int direct() { return id(5); }
int use() { return put(); }

int located() { return at(); }
int same() { return id(4); }
