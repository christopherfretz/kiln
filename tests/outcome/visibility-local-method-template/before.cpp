template<class T> void f() {
    struct L { __attribute__((visibility("hidden"))) void m() {} };
    L{}.m();
}
void g() { f<int>(); }
