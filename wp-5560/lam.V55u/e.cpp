constexpr auto lam = [](int v) { return v + 1; };
constexpr int one = 1;
template <class T, decltype(^^T) R = ^^lam> struct Q {};
Q<int> q;
template <class T, decltype(^^T) R = ^^one> struct Q1 {};
Q1<int> q1;
template <class T, const void *R = &lam> struct P {};
P<int> p;
