struct S { int *p; };
extern int t;
template <S V> int f() { return 1; }
int g() { return f<S{&t}>(); }
