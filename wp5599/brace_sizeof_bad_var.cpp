template<class T> struct B { static_assert(sizeof(T)==0); static constexpr int v = 5; };
template<class T> constexpr int bv = B<T>::v;
decltype(int{sizeof(bv<int>)}) x = 0;
