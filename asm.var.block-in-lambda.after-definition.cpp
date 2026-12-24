int v = 1;
auto l = [] { extern int v __asm__("L"); return v; };
