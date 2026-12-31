namespace app { static struct { int a; } one; }
int f() { return app::one.a; }
