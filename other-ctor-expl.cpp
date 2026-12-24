int x;
template<class T> void f() { x = 1; }
template __attribute__((constructor(200))) void f<int>();
