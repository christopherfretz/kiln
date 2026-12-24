template<class T> void f() {}
template __attribute__((constructor(200))) void f<int>();
