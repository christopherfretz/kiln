template <class T> T dv();
struct S { int size; };
template <class T> using al = decltype(sizeof(int[!requires { dv<T *>()->T::nope::~nope(); } ? 1 : -1]));
template <class T, class = decltype(sizeof(int[!requires { dv<T *>()->T::nope::~nope(); } ? 1 : -1]))> struct A {};
inline int use() { al<S> x = 1; A<S> a; return x != 1; }
