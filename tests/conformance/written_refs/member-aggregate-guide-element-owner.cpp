// A name in the type of an element of an aggregate member class template,
// substituted when its aggregate deduction candidate is formed, belongs to
// the guide (WP-5676).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: member-aggregate-guide-element-owner.refs
struct Y { using x = int; char c[1]; };
struct Z { using x = int; char c[2]; };
template <bool B> struct Select { using type = int; };
template <bool B> using Sel = typename Select<B>::type;
template <class O> struct M {
  template <class T> struct G {
    T t;
    O o;
    Sel<requires(T u) { u.c; requires sizeof(u) == 1; typename O::x; }> s;
  };
};
template <class O, class T> auto pick(int) -> decltype(typename M<O>::G{T{}, O{}, 1}, 1);
int i = sizeof(pick<Y, Y>(0));
