extern int v;
void u() { { extern int v __asm__("L"); } }
int v = 1;
