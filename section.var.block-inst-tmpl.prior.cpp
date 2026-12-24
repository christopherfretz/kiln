extern int v;
template<class T> int u() { __attribute__((section("S"))) extern int v; return v; }
int w = u<int>();
int v = 1;
