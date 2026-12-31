typedef struct { int a; } *P;
static P x;
int f() { return x->a; }
