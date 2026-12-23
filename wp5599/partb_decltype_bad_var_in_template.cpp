template<class T> struct B { static_assert(sizeof(T)==0); static constexpr int v = 5; };
template<class T> constexpr int bv = B<T>::v;
template<class T> decltype(bv<T>) g(){ return 0; }
int r = g<int>();
