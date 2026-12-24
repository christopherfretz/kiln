template<class T> struct S { __attribute__((gnu_inline)) inline void f() {} };
template struct S<int>;
