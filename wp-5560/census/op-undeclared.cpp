using info = decltype(^^int);
constexpr info a1 = ^^nope;
constexpr int c1 = nope;
namespace q { }
constexpr info a2 = ^^q::nope;
constexpr int c2 = q::nope;
struct S { };
constexpr info a3 = ^^S::nope;
constexpr int c3 = S::nope;
