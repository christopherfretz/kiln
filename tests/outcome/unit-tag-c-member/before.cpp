namespace lib { extern "C" struct { int g() { return 1; } } x; }
int f() { return lib::x.g(); }
