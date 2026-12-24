extern int v;
template<class T> int u() { __attribute__((weak)) extern int v; return v; }
int v = 1;
