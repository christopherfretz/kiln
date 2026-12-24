extern int v;
void u() { { __attribute__((section("S"))) extern int v; } }
int v = 1;
