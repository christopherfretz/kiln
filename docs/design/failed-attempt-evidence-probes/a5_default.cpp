// The failure in a default template argument.
struct X {
#ifdef PROOF
  using type = int;
#endif
  using other = int;
};
template<class T, class = typename T::other, class = typename T::type> int f(T);
long f(...);
static_assert(__is_same(decltype(f(X{})), long));
