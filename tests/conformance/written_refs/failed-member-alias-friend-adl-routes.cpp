// Member alias template SFINAE over a hidden friend ADL helper (the
// shared_ptr enable-shared-from-this detection shape): failure with no
// associated friend carries a complete empty route set (`routes=none`), while
// failure against a non-viable hidden friend carries its `adl-friend` route
// (spec/ast.md §18.16.1).
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-member-alias-friend-adl-routes.refs
namespace smart {
template<class T> T&& declval() noexcept;
template<class...> using void_t = void;
template<int Policy> struct RefCount {};

template<class T, int Policy>
struct Holder {
  template<class U>
  using base_t = decltype(find_shared_base(
      declval<const RefCount<Policy>&>(),
      declval<U*>()));

  template<class U, class = void>
  struct has_base { static constexpr bool value = false; };

  template<class U>
  struct has_base<U, void_t<base_t<U>>> { static constexpr bool value = true; };
};

template<class T, int Policy>
struct SharedBase {
  friend const SharedBase*
  find_shared_base(const RefCount<Policy>&, const SharedBase* p) {
    return p;
  }
};
} // namespace smart

namespace user {
struct Plain {};
struct WrongPolicy : smart::SharedBase<WrongPolicy, 1> {};
struct Enabled : smart::SharedBase<Enabled, 0> {};
} // namespace user

static_assert(!smart::Holder<user::Plain, 0>::has_base<user::Plain>::value);
static_assert(!smart::Holder<user::WrongPolicy, 0>::has_base<user::WrongPolicy>::value);
static_assert(smart::Holder<user::Enabled, 0>::has_base<user::Enabled>::value);
