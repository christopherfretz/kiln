struct S { unsigned x = 0; int y = 5; };
template <const S *P> int f() { return 1; }
template <S V> int h() { return f<&V>(); }
int g() { return h<S{}>(); }
