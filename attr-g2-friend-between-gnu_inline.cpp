inline void f();
struct Q { friend __attribute__((gnu_inline)) void f(); };
inline void f() {}
void use() { f(); }
