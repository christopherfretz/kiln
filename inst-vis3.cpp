int fa();
template<class T> struct A { friend __attribute__((visibility("hidden"))) int fa(); };
A<int> a;
int fa() { return 1; } int k() { return fa(); }
