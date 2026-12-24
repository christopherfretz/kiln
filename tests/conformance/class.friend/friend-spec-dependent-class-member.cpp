// [class.friend]/9, [except.spec]/4: as friend-spec-dependent-class.cpp, for
// the forms clang checks: a specialization of a member template of `O<T>`
// itself, its non-template conversion function, and a member of a member
// class of the class template (clang 19/22 and GCC 13 reject each; GCC 14/16.1
// the conversion function `operator int` and the constructor `M::M(int)`).
// WP-5928.
//@ args: -std=c++20
//@ strict-diags
//@ skip(clang): clang rejects each friend declaration here
//@ skip(gcc): GCC 13 rejects each friend declaration here, GCC 14/16.1 `operator int` and the constructor
template <class U> class O {
  template <class V> int m(V);
  template <class V> operator V *();
  operator int();
public:
  template <class V> int n(V);
  template <class V> int o(V) noexcept;
};
template <class T> struct A {
  friend int O<T>::m(T);
  friend O<T>::operator T *();
  friend O<T>::operator int();
  friend int O<T>::n(T) noexcept;
  friend int O<T>::o(T);
};
A<int> a;
template <class T> struct Own {
  class M {
    M(int);
    template <class V> int m(V);
  public:
    template <class V> int n(V);
  };
  friend M::M(int);
  friend int M::m(T);
  friend int M::n(T) noexcept;
};
Own<int> own;
