// A constraint-failed alias template as a child of both a failed partial
// specialization and a concept commits its Failed Alias key with constraint
// delegation and links cleanly to both callers.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-alias-constrained.refs

struct Empty {};
struct HasTag {
  using tag = int;
};

template<class T>
requires requires { typename T::tag; }
using Tagged = typename T::tag;

template<class T, class = void> struct Box {
  static constexpr bool value = false;
};
template<class T> struct Box<T, Tagged<T>> {
  static constexpr bool value = true;
};

template<class T> concept HasTagged = requires { typename Tagged<T>; };

static_assert(!Box<Empty>::value);
static_assert(!HasTagged<Empty>);
static_assert(HasTagged<HasTag>);
