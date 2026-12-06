// Short circuit: the first lookup fails, the second is never reached.
struct X {
#ifdef PROOF
  using first = int;
#endif
};
template<class T> int f(T, typename T::first* = nullptr, typename T::second* = nullptr);
long f(...);
static_assert(__is_same(decltype(f(X{})), long));
