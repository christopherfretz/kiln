struct __attribute__((annotate("a"))) S { int x = 1; };
template <S V> int f() { return 1; }
int g() { return f<S{}>(); }
