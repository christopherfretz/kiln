using info = decltype(^^int);
namespace n { struct T { }; template<class U> struct C { }; }
using n::T; using n::C;
constexpr info a = ^^const T;
constexpr info b = ^^T *;
constexpr info c = ^^struct T;
constexpr info d = ^^T(T);
constexpr info e = ^^C<int> *;
constexpr info f = ^^const C<int>;
