using info = decltype(^^int);
template<class T> concept C = requires(T t) { ^^t; };
constexpr bool b = C<int>;
