using info = decltype(^^int);
namespace n { int f(); struct T { }; }
using n::f; using n::T;
constexpr info a1 = ^^f;
constexpr info a2 = ^^T;
int c1 = f(); T c2;
