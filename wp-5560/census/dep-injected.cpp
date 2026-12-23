using info = decltype(^^int);
template<class T> struct CT { static consteval info r() { return ^^CT; } CT* c(); int a; static consteval info ra() { return ^^CT::a; } static consteval info rb() { return ^^a; } int cb() { return a; } int CT::* cc() { return &CT::a; } };
struct D : CT<int> { static consteval info r() { return ^^CT; } CT* c(); };
constexpr info u1 = CT<int>::r(), u2 = D::r(), u3 = CT<int>::ra(), u4 = CT<int>::rb();
template struct CT<long>;
