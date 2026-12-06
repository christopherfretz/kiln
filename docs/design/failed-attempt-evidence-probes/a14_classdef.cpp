// A class template's default argument fails inside a function signature.
struct X {
#ifdef PROOF
  using type = int;
#endif
};
template<class T, class = typename T::type> struct W {};
template<class T> W<T>* f(T);
long f(...);
static_assert(__is_same(decltype(f(X{})), long));
