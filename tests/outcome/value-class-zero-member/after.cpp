struct I { unsigned x = 0; };
struct S { I i; int y = 5; };
template <S V> int f() { return 1; }
int g() { return f<S{}>(); }
