// Member templates named through a qualifier: `O::In<...>::type` and
// `::lib::O::In<...>::type`, the current instantiation's member template
// (`O<U>::template In<...>`, `::lib::O<U>::In<...>`) against the unqualified
// `In<...>`, and a dependent `::lib::P<U>::template In<...>` commit their
// failed Deduction keys (spec/ast.md §18.14.12, [temp.dep.type]/6, WP-4979).
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: qualified-dependent-id-member.refs

namespace lib {
struct O {
  template <class T> struct In { using type = T; };
};

template <class C> int mu(C &&, typename O::In<typename C::iterator>::type * = nullptr) { return 1; }
int mu(...) { return 2; }
int use_mu() { return mu(1); }
template <class C> int mq(C &&, typename ::lib::O::In<typename C::iterator>::type * = nullptr) { return 1; }
int mq(...) { return 2; }
int use_mq() { return mq(1); }
} // namespace lib

namespace lib {
template <class U> struct Q {
  template <class T> struct In { using type = T; };
  template <class C> static int cu(C &&, typename In<typename C::iterator>::type * = nullptr) { return 1; }
  static int cu(...) { return 2; }
  template <class C> static int cq(C &&, typename Q<U>::template In<typename C::iterator>::type * = nullptr) { return 1; }
  static int cq(...) { return 2; }
  template <class C> static int cg(C &&, typename ::lib::Q<U>::In<typename C::iterator>::type * = nullptr) { return 1; }
  static int cg(...) { return 2; }
};
int use_c() { return Q<int>::cu(1) + Q<int>::cq(1) + Q<int>::cg(1); }

template <class U> struct P {
  template <class T> struct In { using type = T; };
};
template <class U, class C> int du(C &&, typename P<U>::template In<typename C::iterator>::type * = nullptr) { return 1; }
template <class U> int du(...) { return 2; }
int use_du() { return du<int>(1); }
template <class U, class C> int dq(C &&, typename ::lib::P<U>::template In<typename C::iterator>::type * = nullptr) { return 1; }
template <class U> int dq(...) { return 2; }
int use_dq() { return dq<int>(1); }
} // namespace lib
