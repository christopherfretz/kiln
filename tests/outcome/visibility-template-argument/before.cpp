struct __attribute__((visibility("hidden"))) A {};
template<class T> int f() { return 1; }
int g() { return f<A>(); }
