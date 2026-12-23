using info = decltype(^^int);
struct S { };
template<class T> concept C = true;
constexpr info a1 = ^^C<S>;
constexpr bool c1 = C<S>;
