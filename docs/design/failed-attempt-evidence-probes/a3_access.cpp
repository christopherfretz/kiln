// Access failure: PROOF makes the member public.
class X {
#ifdef PROOF
public:
#endif
  using type = int;
};
template<class T> typename T::type f(T);
long f(...);
static_assert(__is_same(decltype(f(X{})), long));
