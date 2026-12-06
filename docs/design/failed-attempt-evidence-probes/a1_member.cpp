// A failing qualified lookup: PROOF adds the member.
struct X {
#ifdef PROOF
  using type = int;
#endif
};
template<class T> typename T::type f(T);
long f(...);
static_assert(__is_same(decltype(f(X{})), long));
