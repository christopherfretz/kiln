using info = decltype(^^int);
class C { int a; };
constexpr info a1 = ^^C::a;
int C::* c1 = &C::a;
