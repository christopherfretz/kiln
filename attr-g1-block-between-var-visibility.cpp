extern int v;
void blk() { __attribute__((visibility("hidden"))) extern int v; }
int v = 1;
