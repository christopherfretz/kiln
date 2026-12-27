#include "var-template-named-only.h"
// Names every variable and uses none, `<9>` in no other unit either.
template<class U> concept Named = requires { plain<9>; sizeof(plain<9>); };
int named() {
  decltype(plain<1>) *p = nullptr;
  static_assert(noexcept(&constant<1>) && alignof(decltype(inl<1>)) >= 4 && Named<int>);
  return (p != nullptr) + (sizeof(plain<1>) + sizeof(constant<1>) + sizeof(inl<1>) + sizeof(tls<1>) + sizeof(itls<1>) +
          sizeof(arr<1>) + sizeof(agg<1>) + sizeof(part<short *>) + sizeof(kept<1>) + sizeof(M::in<1>) +
          sizeof(M::out<1>) + sizeof(M::tl<1>) + sizeof(S<int>::m) + sizeof(S<int>::im) + sizeof(inl<9>) +
          sizeof(M::in<9>) + sizeof(tls<9>) == 0);
}
