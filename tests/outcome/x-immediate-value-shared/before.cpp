consteval int value() { return 1; }
consteval int kept() { return 3; }
inline int put(int a = value()) { return a; }
inline int keep(int a = kept()) { return a; }
int use() { return put(); }
int again() { return put(); }
int same() { return keep(); }
