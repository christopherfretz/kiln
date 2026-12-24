extern int v;
auto l = [] { extern int v __asm__("L"); };
int v = 1;
