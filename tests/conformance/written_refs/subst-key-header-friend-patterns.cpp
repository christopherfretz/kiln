//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-key-header-friend-patterns.refs

struct Fixed { using type = int; };
template<class T, class F = Fixed, class D = typename F::type> struct TypeKey {};
template<class T> concept Big = sizeof(T) > 1;

template<class T> struct FA {
  template<class U>
  friend void fr(U) requires Big<T> { struct L {}; TypeKey<L> use; }
  friend void z(int) { struct L {}; TypeKey<L> use; }
};

template<class T> struct FB {
  template<class U>
  friend void fr(U) requires Big<T> { struct L {}; TypeKey<L> use; }
  friend void z(int) { struct L {}; TypeKey<L> use; }
};
