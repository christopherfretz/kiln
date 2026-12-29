template<class T> void f() {
    struct L { void m() {} };
    L{}.m();
}
void g() { f<int>(); }
