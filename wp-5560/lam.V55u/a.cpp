constexpr auto lam = [](int v) { return v + 1; };
template <class T> constexpr bool b(T) { return true; }
static_assert(b([] { return ^^lam; }));
