constexpr auto lam = [](int v) { return v + 1; };
constexpr int (*p)(int) = lam;
template <class T, decltype(^^T) R = ^^lam> struct Q {};
Q<int> q;
template <class T> constexpr bool c = ^^lam != ^^T;
static_assert(c<int>);
