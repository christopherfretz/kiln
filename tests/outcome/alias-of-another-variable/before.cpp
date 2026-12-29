int a, b;
extern int v __attribute__((alias("a")));
static int w __attribute__((alias("a")));
