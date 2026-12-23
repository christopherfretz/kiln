using info = decltype(^^int);
namespace n { enum class E { a, b }; } 
using enum n::E;
constexpr info a1 = ^^a;     n::E c1 = a;
