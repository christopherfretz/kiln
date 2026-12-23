using info = decltype(^^int);
int f(); struct S { int a; static int s; }; namespace n { int x(); }
constexpr info a1 = ^^[: ^^S :]::a;   auto c1 = &[: ^^S :]::a;
constexpr info a2 = ^^[: ^^n :]::x;   auto c2 = &[: ^^n :]::x;
constexpr info a3 = ^^decltype(S())::s;   int* c3 = &decltype(S())::s;
