namespace lib { int v; }
void h(int x) { asm volatile("" : : "r#_Z3old"(x)); }
