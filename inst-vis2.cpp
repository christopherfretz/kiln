int fa();
template<class T> int t() { __attribute__((visibility("hidden"))) int fa(); return fa(); }
int k() { return t<int>(); }
