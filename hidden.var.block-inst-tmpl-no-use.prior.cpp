extern int v;
template<class T> int u() { __attribute__((visibility("hidden"))) extern int v; return 0; }
int w = u<int>();
int v = 1;
