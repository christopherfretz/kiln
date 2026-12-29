struct S { int x[2] = {0, 5}; };
template <S V> int f() { return 1; }
int g() { return f<S{}>(); }
