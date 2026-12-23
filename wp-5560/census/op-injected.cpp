using info = decltype(^^int);
template<class T> struct CT { constexpr static info r() { return ^^CT; } CT* c(); };
struct D : CT<int> { constexpr static info r() { return ^^CT; } CT* c(); };
constexpr info u1 = CT<int>::r(), u2 = D::r();
