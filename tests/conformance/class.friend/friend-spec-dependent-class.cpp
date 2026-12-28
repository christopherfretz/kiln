// [class.friend]/9, [except.spec]/4: a friend declaration of a class template
// that names a member of a class depending on a template parameter (`O<T>`,
// `O<T>::I`) is not checked for access to that member, and a specialization of
// a member template not for its exception specification (deviation; clang
// 19/22 accept each; GCC 14/16.1 reject the non-template constructors and
// the destructor for access, GCC 13 the member templates as well). WP-5928.
//@ args: -std=c++20
//@ strict-diags
//@ skip(gcc): GCC checks the access of a constructor and a destructor, and GCC 13 of a member template too
template <class U> class O {
  O(int);
  ~O();
public:
  struct I {
    template <class V> int n(V);
    template <class V> int o(V) noexcept;
    template <class V> constexpr int p(V) noexcept(sizeof(V) == 1);
  private:
    I(int);
    template <class V> int m(V);
    template <class V> I(V *);
  };
};
template <class U> class Q {
  template <class V> Q(V);
};
template <class U> using Alias = O<U>;
template <class U> struct Wrap { using type = O<U>; };
template <class T> struct Private {
  friend O<T>::O(T);
  friend O<T>::~O();
  friend Q<T>::Q(T);
  friend O<T>::I::I(T);
  friend O<T>::I::I(T *);
  friend int O<T>::I::m(T);
  friend int Alias<T>::I::m(T *);
  friend int Wrap<T>::type::I::m(T **);
};
Private<int> priv;
template <class T> struct Noexcept {
  friend int O<T>::I::n(T) noexcept;
  friend int O<T>::I::n(T *) noexcept(sizeof(T) == 4);
  friend int O<T>::I::o(T);
  friend int O<T>::I::p(T) noexcept;
  friend constexpr int O<T>::I::p(T *);
};
Noexcept<int> exc;
template <class T> struct Same {
  friend int O<T>::I::n(T) noexcept(false);
  friend int O<T>::I::o(T) noexcept;
};
Same<int> same;
// The friend changes nothing of the specialization.
int f(O<int>::I &i) {
  static_assert(!noexcept(i.n(1)) && !noexcept(i.n(&i)) && noexcept(i.o(1)));
  static_assert(!noexcept(i.n((int *)nullptr)) && !noexcept(i.p(1)));
  return 0;
}
