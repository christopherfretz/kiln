// The std::forward shape: the explicit argument is substituted (a lookup
// binds), then the candidate is rejected by a conversion.
template<class T> struct rr { using type = T; };
template<class T> struct rr<T&> { using type = T; };
template<class T> T&& fwd(typename rr<T>::type& t);
template<class T> T&& fwd(typename rr<T>::type&& t);
struct S {};
#ifdef PROOF
template<> struct rr<S&> { using type = S&; };
#endif
S s;
static_assert(__is_same(decltype(fwd<S&>(s)), S&));
