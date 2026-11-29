// [temp.friend]/5, [temp.over.link]/6-7: valid controls for [temp.friend]/5
// member friend class templates in a non-template class (plain, constrained,
// requires-clause, dependent NTTP/type-constraint/requires-clause, TTP, pack,
// partial specialization, nested path), accepted without warnings and granting
// access while denying sibling member class templates.
// clang 19 has a bug rejecting valid type-constraints / requires-clauses on
// [temp.friend]/5 member class template friends; clang 22 and GCC agree.
//@ requires: clang>=22
//@ expect: run
//@ strict-diags
//@ stdout: 1 2 3 4 5 6 7 8 9 10 0
#include <cstdio>

template <class T> concept C = sizeof(T) == 4;
template <class A, class B> concept Same = __is_same(A, B);
template <class> struct Box {};

class S;

template <class T> struct O {
  template <class U> struct In { static int get(const S &s); };
  template <C U> struct CIn { static int get(const S &s); };
  template <class U> requires C<U> struct RIn { static int get(const S &s); };
  template <T N> struct DY { static int get(const S &s); };
  template <Same<T> U> struct ConD { static int get(const S &s); };
  template <class U> requires Same<T, U> struct ReqD { static int get(const S &s); };
  template <template <class> class F> struct Z { static int get(const S &s); };
  template <class... U> struct P { static int get(const S &s); };
  struct Mid {
    template <class U> struct In { static int get(const S &s); };
  };
  template <class U> struct Other { static int get(const S &s); };
};

template <class T> struct O<T *> {
  template <int N> struct In { static int get(const S &s); };
};

class S {
  template <class T> template <class V> friend struct O<T>::In;
  template <class T> template <C V> friend struct O<T>::CIn;
  template <class T> template <class V> requires C<V> friend struct O<T>::RIn;
  template <class T> template <T N> friend struct O<T>::DY;
  template <class T> template <Same<T> V> friend struct O<T>::ConD;
  template <class T> template <class V> requires Same<T, V> friend struct O<T>::ReqD;
  template <class T> template <template <class> class G> friend struct O<T>::Z;
  template <class T> template <class... V> friend struct O<T>::P;
  template <class T> template <int M> friend struct O<T *>::In;
  template <class T> template <class V> friend struct O<T>::Mid::In;
  int x = 1;
};

template <class T> template <class U> int O<T>::In<U>::get(const S &s) { return s.x; }
template <class T> template <C U> int O<T>::CIn<U>::get(const S &s) { return s.x + 1; }
template <class T> template <class U> requires C<U> int O<T>::RIn<U>::get(const S &s) {
  return s.x + 2;
}
template <class T> template <T N> int O<T>::DY<N>::get(const S &s) { return s.x + 3; }
template <class T> template <Same<T> U> int O<T>::ConD<U>::get(const S &s) { return s.x + 4; }
template <class T> template <class U> requires Same<T, U> int O<T>::ReqD<U>::get(const S &s) {
  return s.x + 5;
}
template <class T> template <template <class> class F> int O<T>::Z<F>::get(const S &s) {
  return s.x + 6;
}
template <class T> template <class... U> int O<T>::P<U...>::get(const S &s) { return s.x + 7; }
template <class T> template <int N> int O<T *>::In<N>::get(const S &s) { return s.x + 8; }
template <class T> template <class U> int O<T>::Mid::In<U>::get(const S &s) { return s.x + 9; }
template <class T> template <class U> int O<T>::Other<U>::get(const S &s) {
  auto check = [](const auto &r) {
    if constexpr (requires { r.x; }) return r.x;
    else return 0;
  };
  return check(s);
}

int main() {
  S s;
  std::printf("%d %d %d %d %d %d %d %d %d %d %d\n", O<int>::In<char>::get(s),
              O<int>::CIn<int>::get(s), O<int>::RIn<int>::get(s), O<int>::DY<1>::get(s),
              O<int>::ConD<int>::get(s), O<int>::ReqD<int>::get(s), O<int>::Z<Box>::get(s),
              O<int>::P<char, short>::get(s), O<int *>::In<1>::get(s),
              O<int>::Mid::In<char>::get(s), O<int>::Other<char>::get(s));
}
