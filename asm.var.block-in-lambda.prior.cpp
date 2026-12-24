extern int v;
auto l = [] { extern int v __asm__("L"); return v; };
int v = 1;
