#include <meta>
struct S {};
template <class T> struct C {
  template <class U> using N = U;
#if K == 0
  static consteval std::meta::info a() { return ^^C<S>::N; }
#else
  static consteval std::meta::info a() { return ^^C<T>::N; }
#endif
};
static_assert(C<S>::a() == ^^C<S>::N);
int main() {}
