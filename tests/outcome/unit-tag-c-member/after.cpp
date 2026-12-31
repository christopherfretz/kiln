namespace app { extern "C" struct { int g() { return 1; } } x; }
int f() { return app::x.g(); }
