extern int v;
template<class T> int u() { __attribute__((visibility("hidden"))) extern int v; return v; }
int v = 1;
