union S { int a; char b; constexpr S() : a(1) {} };
template <S V> int f() { return 1; }
int g() { return f<S{}>(); }
