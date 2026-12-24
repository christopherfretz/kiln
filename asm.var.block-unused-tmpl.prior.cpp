extern int v;
template<class T> int u() { extern int v __asm__("L"); return v; }
int v = 1;
