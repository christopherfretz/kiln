using info = decltype(^^int);
namespace n { struct T { struct M { }; int a; }; template<class U> struct C { }; namespace k { } int f(); }
using n::T; using n::C; namespace m { using n::T; using n::f; }
constexpr info f = ^^T::M;
constexpr info g = ^^m::T::a;
