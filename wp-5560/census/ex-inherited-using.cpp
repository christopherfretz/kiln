using info = decltype(^^int);
struct B { int g(); }; struct P : private B { using B::g; };
constexpr info a3 = ^^P::g;
