extern int v;
template<class T> int u() { extern int v __asm__("L"); return v; }
int w = u<int>();
int v = 1;
