using info = decltype(^^int);
struct S { ~S(); };
constexpr info a1 = ^^S::~S;
void c1(S* p) { p->S::~S(); p->~S(); }
