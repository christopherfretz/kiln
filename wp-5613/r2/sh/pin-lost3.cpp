template <class T> T dv();
struct S { using type = S; };
template <class T> constexpr auto f(T t) -> decltype([](auto) -> decltype(sizeof(int[requires { dv<T *>()->T::nope::~nope(); } ? 1 : -1])) { return 0; }(t)) { return 1; }
constexpr int f(...) { return 0; }
inline int use() { return f(S{}) + f(S{}) + f(S{}); }
