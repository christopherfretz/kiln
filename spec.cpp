#include <meta>
struct S {};
template <class T> struct C {
  template <class U> using N = U;
  static consteval std::meta::info a() { return ^^N<S>; }
  static consteval std::meta::info b() { return ^^N<T>; }
};
#if K == 0
static_assert(C<S>::a() == ^^C<S>::N<S>);
#elif K == 1
static_assert(std::meta::parent_of(C<S>::a()) == ^^C<S>);
#elif K == 2
static_assert(C<S>::b() == ^^C<S>::N<S>);
#endif
int main() {}
