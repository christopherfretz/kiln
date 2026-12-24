template<class T> void f() {}
template __attribute__((constructor)) void f<int>();
