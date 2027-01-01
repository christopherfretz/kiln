namespace lib { struct { int a; } one; }
int f() { return lib::one.a; }
