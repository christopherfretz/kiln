int fa();
template<class T> struct A { friend __attribute__((visibility("hidden"))) int fa(); };
A<int> a;
int k() { return fa(); }
