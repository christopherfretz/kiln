int a = 1, b = 2, c = 3; int g(int x) { return x + 4 + 5 + 6; }
template<class T> void f() {}
template __attribute__((constructor(200))) void f<int>();
