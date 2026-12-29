template<class T> auto h(T t) { return sizeof(t); }
int k(int);
int f() { int k(int x = h([a = 1] { return a; })); return k(); }
