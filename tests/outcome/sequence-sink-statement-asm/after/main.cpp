#include "api.h"
void m() { asm volatile("":::"memory"); }
int main() { m(); return 0; }
