template<class T> auto h(T t) { return sizeof(t); }
void g(int x = h([a = 1L] { return a; })) {}
int f() { g(); return 0; }
