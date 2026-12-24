template<class T> void f() {}
template __attribute__((destructor(200))) void f<int>();
