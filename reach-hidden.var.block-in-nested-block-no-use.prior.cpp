extern int v;
void u() { { __attribute__((visibility("hidden"))) extern int v; } }
int v = 1;
