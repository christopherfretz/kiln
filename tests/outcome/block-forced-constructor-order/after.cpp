inline void g() { struct L { __attribute__((constructor)) static void c() {} }; }
inline void f() { struct L { __attribute__((constructor)) static void c() {} }; }
