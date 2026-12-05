// GNU spelling of the forwarding reference case in [dcl.type.auto.deduct]/4 (WP-4609).
//@ std: c++20

int value;

template<__auto_type&& Ref> struct Forward {
  using Type = decltype(Ref);
  static constexpr auto address = &Ref;
};

static_assert(__is_same(Forward<value>::Type, int&));
static_assert(Forward<value>::address == &value);
