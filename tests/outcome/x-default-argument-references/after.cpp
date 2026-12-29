int named();
inline int put(int a = named()) { return a; }
int first() { int r = put(); constexpr auto i = ^^int; return r; }
int second() { return put(); }
