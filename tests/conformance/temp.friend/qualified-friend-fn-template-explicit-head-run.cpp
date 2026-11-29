// [temp.over.link]/6, [temp.friend]/1: valid control for the `template<>`
// implicit-specialization qualified friend function template form and the
// explicit-specialization qualified friend function template form inside a
// class template (unconstrained and constrained), accepted and granting access.
// clang warns -Wunsupported-friend and turns off access control for the
// `template<>` form; GCC rejects `template<>` in class scope and fails on
// constrained `E<int>::gc` inside a class template.
//@ expect: run
//@ skip(clang): clang warns -Wunsupported-friend on template<> template<...> friend A<int>::g in a class template
//@ skip(gcc): GCC rejects explicit specialization template<> in class scope and fails on constrained E<int>::gc in a class template
//@ strict-diags
//@ stdout: 7 8 9 10
#include <cstdio>

template <class T> concept C = sizeof(T) == 4;

template <class V> class S;
template <class T> struct A {
  template <class U> static int g(U, const S<T> &);
  template <class U> requires C<U> static int gc(U, const S<T> &);
};
template <class V> class S {
  template <> template <class U> friend int A<int>::g(U, const S<int> &);
  template <> template <class U> requires C<U> friend int A<int>::gc(U, const S<int> &);
  int x = 7;
  int y = 8;
};
template <class T> template <class U> int A<T>::g(U, const S<T> &s) { return s.x; }
template <class T> template <class U> requires C<U> int A<T>::gc(U, const S<T> &s) { return s.y; }

template <class V> class SE;
template <class T> struct E {
  template <class U> static int g(U, const SE<T> &);
};
template <> struct E<int> {
  template <class U> static int g(U, const SE<int> &);
  template <class U> requires C<U> static int gc(U, const SE<int> &);
};
template <class V> class SE {
  template <class U> friend int E<int>::g(U, const SE<int> &);
  template <class U> requires C<U> friend int E<int>::gc(U, const SE<int> &);
  int x = 9;
  int y = 10;
};
template <class U> int E<int>::g(U, const SE<int> &s) { return s.x; }
template <class U> requires C<U> int E<int>::gc(U, const SE<int> &s) { return s.y; }

int main() {
  S<int> s;
  SE<int> se;
  std::printf("%d %d %d %d\n", A<int>::g('a', s), A<int>::gc(1, s), E<int>::g('a', se),
              E<int>::gc(1, se));
}
