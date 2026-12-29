int a, b;
extern int v __attribute__((alias("b")));
static int w __attribute__((alias("a")));
