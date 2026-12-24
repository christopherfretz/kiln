extern int v;
void blk() { __attribute__((section("sec_a"))) extern int v; }
int v = 1;
