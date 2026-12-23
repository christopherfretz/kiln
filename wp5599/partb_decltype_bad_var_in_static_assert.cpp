template<class T> struct B { static_assert(sizeof(T)==0); static constexpr int v = 5; };
template<class T> constexpr int bv = B<T>::v;
static_assert(sizeof(decltype(bv<int>)) == sizeof(int));
