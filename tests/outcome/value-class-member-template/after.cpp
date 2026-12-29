struct S { unsigned x = 0; int y = 5; };
struct K { template <S V> int m() { return 1; } };
int g() { return K{}.m<S{}>(); }
