using info = decltype(^^int);
template<class T> struct X { static int g() requires (sizeof(T) > 1); static int g() requires (sizeof(T) == 1); static int h(); static int h() requires (sizeof(T) > 1); };
constexpr info a1 = ^^X<int>::g;
int (*c1)() = &X<int>::g;
