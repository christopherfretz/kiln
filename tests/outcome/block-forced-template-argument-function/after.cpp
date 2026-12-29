template<class T = decltype([] { struct L { __attribute__((used)) static int k() { return 2; } }; })> void h() {}
void f() { h(); }
