struct I { unsigned x = 3; };
struct S { I i[2]; int y = 5; };
template <S V> int f() { return 1; }
int g() { return f<S{}>(); }
