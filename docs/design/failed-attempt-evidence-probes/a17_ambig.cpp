// Failure kinds: ambiguity (PROOF removes one base member).
struct A { using type = int; };
struct B {
#ifndef PROOF
  using type = long;
#endif
};
struct X : A, B {};
template<class T> typename T::type f(T);
long long f(...);
static_assert(__is_same(decltype(f(X{})), long long));
