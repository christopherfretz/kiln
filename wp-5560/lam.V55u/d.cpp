constexpr auto lam = [](int v) { return v + 1; };
template <class T, const void *R = &lam> struct P {};
P<int> p;
template <class T> constexpr bool e = &lam != nullptr;
static_assert(e<int>);
