// A candidate whose explicit-argument substitution resolves dependent lookups
// cleanly before being rejected by deduction mismatch commits a Rejected
// Deduction key with no failure point and zero unaccounted misses.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-deduction-rejected.refs

template<class T> struct remove_ref {
  using type = T;
};
template<class T> struct remove_ref<T &> {
  using type = T;
};

template<class T> T &&forward_val(typename remove_ref<T>::type &t) {
  return static_cast<T &&>(t);
}
template<class T> T &&forward_val(typename remove_ref<T>::type &&t) {
  return static_cast<T &&>(t);
}

struct Item {};

Item &use(Item &x) { return forward_val<Item &>(x); }
static_assert(__is_same(decltype(forward_val<Item &>(*(Item *)0)), Item &));
