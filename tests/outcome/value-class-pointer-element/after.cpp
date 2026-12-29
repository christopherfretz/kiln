struct S { int *p; };
extern int t[2];
template <S V> int f() { return 1; }
int g() { return f<S{&t[0]}>(); }
