// The failure in a requires-clause.
struct X {
#ifdef PROOF
  using type = int;
#endif
};
template<class T> requires requires { typename T::type; } int f(T);
long f(...);
static_assert(__is_same(decltype(f(X{})), long));
