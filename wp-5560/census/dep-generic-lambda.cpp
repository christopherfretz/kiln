using info = decltype(^^int);
int f();
auto l = [](auto x) consteval { return ^^x != ^^f; };
static_assert(l(1));
auto lc = [](auto x) { return x; };
int z = lc(1);
