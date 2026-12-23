template <class T> T dv();
struct S {};
template <class T, decltype(sizeof(int[!requires { dv<T *>()->T::nope::~nope(); } ? 1 : -1])) N> struct B {};
B<S, 1> b;
