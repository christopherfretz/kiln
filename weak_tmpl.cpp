void f(); template<class T> void never() { void f() __attribute__((weak)); } int main() { if (0) f(); void (*volatile p)() = f; return p == 0; }
