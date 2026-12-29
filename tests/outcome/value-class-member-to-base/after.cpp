struct B { int x = 0; };
struct S : B { int y = 5; };
template <S V> int f() { return 1; }
int g() { return f<S{}>(); }
