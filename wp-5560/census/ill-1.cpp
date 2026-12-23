using info = decltype(^^int);
int ov(int); int ov(long);
namespace q { int ov(int); int ov(long); }
constexpr info a = ^^ov;
constexpr auto b = &ov;
constexpr info c = ^^q::ov;
constexpr auto d = &q::ov;
constexpr info e = ^^q::nope;
constexpr auto f = &q::nope;
