using info = decltype(^^int);
int f(); struct S { int a; };
constexpr info r = ^^f;
constexpr info a1 = ^^[: r :];
constexpr info a2 = ^^[: ^^f :];
constexpr info a3 = ^^[: ^^S :]::a;
constexpr info a4 = ^^typename [: ^^S :];
