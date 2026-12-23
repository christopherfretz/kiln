using info = decltype(^^int);
int f();
constexpr info a1 = (^^f);
constexpr bool a2 = ^^f == ^^f;
constexpr info a3[] = { ^^f, ^^::f };
