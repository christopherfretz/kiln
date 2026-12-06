// A rejected deduction inside a caller key (an alias and a constraint).
struct X {
#ifdef PROOF
  using type = int;
#endif
};
template<class T> typename T::type pick(T);
long pick(...);
template<class T> using R = decltype(pick(T()));
template<class T> concept C = requires(T t) { pick(t); } && __is_same(decltype(pick(T())), long);
static_assert(__is_same(R<X>, long));
static_assert(C<X>);
