struct S { decltype([](int){}) l{}; int y = 5; };
template <S V> int f() { return 1; }
int g() { return f<S{}>(); }
