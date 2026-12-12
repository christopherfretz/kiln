// A nested key reaches an instantiation whose caller events hold a Miss (a
// keyless rejected attempt in its definition), queued lazily, and then reads
// an initializer that charges a miss only to a key without one (WP-5039):
// the queued miss counts, so the base-clause keys keep one miss as the eager
// visit gave them (spec/ast.md §18.9.3, §18.14.11).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: nested-key-queued-miss-charge.refs

template<class T, class L = decltype([]{})> auto miss_fn(int) -> typename T::missing;
template<class T> long miss_fn(...);
template<int N> struct B {};
struct Tag { static constexpr int extra = 1; };

// Reached directly under the base-clause key, then its initializer is read.
template<class T> struct R {
  using mt = decltype(miss_fn<T>(0));
  static constexpr int value = sizeof(T) + T::extra;
};
template<class T> struct D : B<R<T>::value> {};
D<Tag> d;

// Reached under a variable template's initializer key, whose share of its
// frame the base-clause key receives when that key closes.
template<class T> struct Q {
  using mt = decltype(miss_fn<T*>(0));
  static constexpr int value = sizeof(T);
};
template<class T> constexpr int q_v = Q<T>::value;
template<class T> struct E : B<q_v<T>> {};
E<Tag> e;
