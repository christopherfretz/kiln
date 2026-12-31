namespace app { struct { int a; } one; }
int f() { return app::one.a; }
