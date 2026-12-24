int x;
template<class T> __attribute__((constructor(200))) void f() { x = 1; }
template void f<int>();
