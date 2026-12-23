template <class T> T dv();
struct S {};
template <class T> using al = decltype(sizeof(int[!requires { dv<T *>()->T::nope::~nope(); } ? 1 : -1]));
al<S> x;
