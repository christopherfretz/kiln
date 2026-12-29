template<class T = decltype([] { struct L { __attribute__((used)) static int k() { return 1; } }; })> void h() {}
void f() { h(); }
