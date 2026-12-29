struct S { unsigned x = 0; int y = 5; };
template <S V = S{}> int f() { return 1; }
int g() { return f<>(); }
