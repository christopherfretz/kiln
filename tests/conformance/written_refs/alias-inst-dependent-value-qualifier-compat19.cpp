// spec/sema-templates.md §4.10: a member of a class template specialization
// whose written arguments hold an array bound over an unexpanded pack. The
// specialization is chosen in the pattern, where the type trait reads the
// placeholder `false` (WP-6347), and the reference to its member does not show
// the pack. At clang compat 19 the uses in `variable`, `enumerator` and
// `function` therefore keep their arguments as written and are no place of the
// key `Pa<false, U>`, which stays certified (WP-5845). The use in
// `member_type` still is one: the type that `sizeof` names does not show the
// bound of its qualifier (WP-6347).
//@ std: c++20
//@ requires: clang<22
//@ args: -fkiln-written-ref-keys
//@ written-refs: alias-inst-dependent-value-qualifier-compat19.refs
template <class...> using V = void;
template <bool B> struct Co { using type = long; };
template <> struct Co<false> { using type = char; };
template <class X, class Y> struct Pair { X x; Y y; };
template <class X> struct Size {
  using type = X;
  static constexpr bool two = sizeof(X) == 2;
  enum { is_two = sizeof(X) == 2 };
  static constexpr bool f() { return sizeof(X) == 2; }
};

#define SIZE (sizeof(V<decltype(sizeof(T))> *) != 0)
#define BOUND char[__is_same(V<decltype(sizeof(T))>, void) + 1]
template <bool B, class X> using Pa = Pair<typename Co<B>::type, X>;
template <class U> int plain(Pa<false, U> v);
template <class U, class... T> int variable(Pa<SIZE && Size<BOUND>::two, U>... v);
template <class U, class... T> int enumerator(Pa<SIZE && Size<BOUND>::is_two, U>... v);
template <class U, class... T> int function(Pa<SIZE && Size<BOUND>::f(), U>... v);
template <class U, class... T> int member_type(Pa<SIZE && sizeof(typename Size<BOUND>::type) == 2, U>... v);
int i = plain<short>({});
