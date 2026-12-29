struct S { union { unsigned a = 1; float b; }; int y = 5; };
template <S V> int f() { return 1; }
int g() { return f<S{}>(); }
