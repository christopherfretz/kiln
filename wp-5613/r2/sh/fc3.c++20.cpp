template <class T> T dv();
struct S { using type = S; };
template <class U> struct G { template <class V> constexpr auto operator()(V) -> decltype(sizeof(int[requires { dv<V *>()->V::nope::~nope(); } ? 1 : -1])) { return 0; } };
template <class T> constexpr auto f(T t) -> decltype(G<T>{}(t)) { return 1; }
constexpr int f(...) { return 0; }
int use() { return f(S{}) + f(S{}) + f(S{}); }
