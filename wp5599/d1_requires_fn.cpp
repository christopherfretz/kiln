template<class T> constexpr int five(){return 5;}
template<class T> concept C = requires { char{five<T>()}; };
static_assert(C<int>);
