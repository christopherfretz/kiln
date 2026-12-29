namespace app {
template<int> int f() { return 1; }
int g() { return f<0>(); }
template int f<0>();
int k() { return f<0>(); }
}
