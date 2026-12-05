// The dependent template-id's prefix represents a single written occurrence.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-partial-dependent-template-qualifier.refs
template<class T> struct E4 {
  template<class U> struct Z { using type = int; };
};
struct Input { using X = void; };
template<class T, class> struct E {};
template<class T>
struct E<T, typename E4<typename T::X>::template Z<int>::type> {
  static constexpr int present = 1;
};
static_assert(E<Input, int>::present == 1);
