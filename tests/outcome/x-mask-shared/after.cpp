// A line above.
int take(int line = __LINE__);
struct S { int line = __LINE__; };
int once() { return take(); }
int twice() { return take() + take(); }
int member() { return S{}.line; }
