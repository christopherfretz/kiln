namespace lib {
static struct { int n; } *ptr, obj;
int f() { return ptr->n + obj.n; }
}
