template <class T> T dv();
struct S {};
template <class T, class U = decltype(sizeof(int[!requires { dv<T *>()->T::nope::~nope(); } ? 1 : -1]))> struct A {};
A<S> a;
