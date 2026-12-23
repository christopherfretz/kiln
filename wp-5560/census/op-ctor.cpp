using info = decltype(^^int);
struct S { S(); };
constexpr info a1 = ^^S::S;
