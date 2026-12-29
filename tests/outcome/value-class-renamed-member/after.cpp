struct S { int z = 0; int y = 5; };
template <S V> int f() { return 1; }
int g() { return f<S{}>(); }
