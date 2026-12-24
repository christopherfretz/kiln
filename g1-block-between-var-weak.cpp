extern int v;
void blk() { __attribute__((weak)) extern int v; }
int v = 1;
