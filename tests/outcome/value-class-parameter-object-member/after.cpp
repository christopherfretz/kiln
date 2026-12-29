struct S { unsigned x = 0; int y = 5; };
template <const int *P> int f() { return 1; }
template <S V> int h() { return f<&V.y>(); }
int g() { return h<S{}>(); }
