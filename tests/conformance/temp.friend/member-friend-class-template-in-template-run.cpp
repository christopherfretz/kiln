// [temp.friend]/5, [temp.over.link]/6-7: valid control for [temp.friend]/5
// member friend class templates inside a class template `S<W>`, including
// dependent NTTP and type-constraint parameters matching `S<int>` and granting
// access while denying non-befriended siblings.
//@ expect: run
//@ oracle: gcc
//@ skip(clang): clang ignores [temp.friend]/5 member class template friends in class templates (-Wunsupported-friend)
//@ strict-diags
//@ diag: 27:61 warning "for friend class declaration is not supported; turning off access control for 'S'"
//@ diag: 28:57 warning "for friend class declaration is not supported; turning off access control for 'S'"
//@ diag: 29:63 warning "for friend class declaration is not supported; turning off access control for 'S'"
//@ stdout: 7 8 9 0
#include <cstdio>

template <class A, class B> concept Same = __is_same(A, B);

template <class W> class S;

template <class T> struct O {
  template <class U> struct In { static int get(const S<int> &s); };
  template <int N> struct Y { static int get(const S<int> &s); };
  template <Same<int> U> struct Q { static int get(const S<int> &s); };
  template <class U> struct Other { static int get(const S<int> &s); };
};

template <class W> class S {
  template <class T> template <class V> friend struct O<T>::In;
  template <class T> template <W N> friend struct O<T>::Y;
  template <class T> template <Same<W> V> friend struct O<T>::Q;
  int x = 7;
};

template <class T> template <class U> int O<T>::In<U>::get(const S<int> &s) { return s.x; }
template <class T> template <int N> int O<T>::Y<N>::get(const S<int> &s) { return s.x + 1; }
template <class T> template <Same<int> U> int O<T>::Q<U>::get(const S<int> &s) { return s.x + 2; }
template <class T> template <class U> int O<T>::Other<U>::get(const S<int> &s) {
  auto check = [](const auto &r) {
    if constexpr (requires { r.x; }) return r.x;
    else return 0;
  };
  return check(s);
}

int main() {
  S<int> s;
  std::printf("%d %d %d %d\n", O<char>::In<short>::get(s), O<char>::Y<1>::get(s),
              O<char>::Q<int>::get(s), O<char>::Other<short>::get(s));
}
