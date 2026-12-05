// [temp.friend]/9 (WP-4386): generic-lambda template heads inside a friend
// function template's requires-clause — head requires-clause, non-type
// template parameter type (`<T N = 0>`), and template parameter default
// argument (`<class V = T>`) — depend on the enclosing template parameter `T`
// and must keep the friend distinct across specializations of the enclosing
// class (`S<int>` and `S<long>`).
//@ expect: compile-ok
//@ std: c++20
//@ oracle: gcc
//@ skip(clang): clang 19 rejects <T N = 0> and <class V = T>, and clang 22 rejects <class V = T>, as redefinitions

template <class T> struct S {
  template <class U>
  requires ([]<class V> requires (sizeof(T) > 0) (V) { return true; }(0))
  friend void lam_head_req(U) {}

  template <class U>
  requires ([]<T N = 0>() { return true; }())
  friend void lam_nttp_ty(U) {}

  template <class U>
  requires ([]<class V = T>() { return true; }())
  friend void lam_tparm_def(U) {}

  template <class U>
  requires ([]<int N = sizeof(T)>() { return N > 0; }())
  friend void lam_nttp_def(U) {}
};

void instantiate() {
  S<int> a;
  S<long> b;
  (void)a;
  (void)b;
}
