struct S { unsigned x = 0; int y = 5; };
template <S V> int f() { return 1; }
int g() { if constexpr (false) return f<S{}>(); else return 2; }
