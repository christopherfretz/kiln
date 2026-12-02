// [dcl.fct.default]/5, [temp.inst]/5 (WP-3954): using f's default
// argument inside m's default argument queues g at that use.
template<class T> int g(T t) { return t(); }
int f(int x = g([] { return 1; }));
int f(int x) { return x; }
template<class T> int k(T t) { return t(); }
int m(int y = f());
int a() { return k([] { return 2; }); }
int b() { return m(); }
int m(int y) { return y; }
