using info = decltype(^^int);
struct B { int a; static int s; int g(); }; struct D : B { }; struct P : private B { using B::g; };
constexpr info a1 = ^^D::a;  auto c1 = &D::a;
constexpr info a2 = ^^D::s;  int* c2 = &D::s;
constexpr info a3 = ^^D::g;  auto c3 = &D::g;
