static void u() { struct { int m() { return 1; } } a; (void)a; }
struct { int m() { return 3; } } v;
int f() { return v.m(); }
