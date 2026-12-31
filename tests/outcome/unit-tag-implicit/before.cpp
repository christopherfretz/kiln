static struct { int n; } x[__builtin_strlen("ab")];
int f() { return x[1].n; }
