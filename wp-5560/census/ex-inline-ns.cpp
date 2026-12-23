using info = decltype(^^int);
inline namespace i { int f(); extern int v; } namespace o { inline namespace j { int w(); } }
constexpr info a1 = ^^f; int c1 = f();
constexpr info a2 = ^^o::w; int c2 = o::w();
constexpr info a3 = ^^o::j; int c3 = o::j::w();
