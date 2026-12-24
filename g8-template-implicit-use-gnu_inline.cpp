template<class T> __attribute__((gnu_inline)) inline void f() {}
void use() { f<int>(); }
