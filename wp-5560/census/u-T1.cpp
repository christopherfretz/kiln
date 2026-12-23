using info = decltype(^^int);
namespace n { struct T { }; template<class U> struct C { }; }
using n::T; using n::C;
constexpr info f = ^^C<int>;
