struct S { int (*p)() = [] { return 1; }; };
template <S V> int f() { return 1; }
int g() { return f<S{}>(); }
