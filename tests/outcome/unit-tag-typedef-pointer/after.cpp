typedef struct { long a; } *P;
static P x;
int f() { return x->a; }
