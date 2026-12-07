// A constrained alias template failing its associated constraints commits an
// Unsatisfied Satisfaction key linked by its callers, and an alias whose body
// fails on that constrained template commits a Failed Alias key with its
// constraint delegation.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-alias-constrained.refs

struct Empty {};
struct HasTag {
  using tag = int;
};

template<class T> requires requires { typename T::tag; } using Tagged = typename T::tag;

template<class T> using WrapTagged = Tagged<T>;

template<class T, class = void> struct Box {
  static constexpr bool value = false;
};
template<class T> struct Box<T, Tagged<T>> {
  static constexpr bool value = true;
};

template<class T, class = void> struct WrapBox {
  static constexpr bool value = false;
};
template<class T> struct WrapBox<T, WrapTagged<T>> {
  static constexpr bool value = true;
};

template<class T> concept HasTagged = requires { typename Tagged<T>; };
template<class T> concept HasWrapTagged = requires { typename WrapTagged<T>; };

static_assert(!Box<Empty>::value);
static_assert(!WrapBox<Empty>::value);
static_assert(!HasTagged<Empty>);
static_assert(!HasWrapTagged<Empty>);
static_assert(HasTagged<HasTag>);
static_assert(HasWrapTagged<HasTag>);
