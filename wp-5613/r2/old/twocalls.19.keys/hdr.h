template <class T> T dv();
struct S { int size; };
template <class T> constexpr auto f(T t) -> decltype(sizeof(int[requires { dv<T *>()->T::nope::~nope(); } ? 1 : -1])) { return 1; }
constexpr int f(...) { return 0; }
template <class T> constexpr auto g(T t) -> decltype([](auto x) -> decltype(x.nope) { return 0; }(t)) { return 1; }
constexpr int g(...) { return 0; }
inline int use() { return g(S{}) + g(S{}) + g(S{}); }
