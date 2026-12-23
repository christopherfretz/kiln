template <class T> T dv();
struct S { int size; };
template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)sizeof(int[requires { dv<T *>()->T::nope::~nope(); } ? 1 : -1]))> { static constexpr int v = 1; };
inline int use() { return P<S>::v; }
