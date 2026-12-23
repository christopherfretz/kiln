template <class T> T dv();
struct S {};
template <class T> using al = decltype(sizeof(int[!requires { dv<T *>()->T::nope::~nope(); } ? 1 : -1]));
template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)al<T>())> { static constexpr int v = 1; };
static_assert(P<S>::v == 1);
