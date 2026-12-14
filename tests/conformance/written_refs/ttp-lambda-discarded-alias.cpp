// [temp.alias]/3. When the enclosing function binds TT to Discard, the
// canonical type of TT<...> is int. The generic lambda still substitutes
// the written argument and accounts for its dependent member lookup.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: ttp-lambda-discarded-alias.refs

template <class> using Discard = int;
template <class> constexpr bool value = false;
template <bool> struct Select {};
struct HasType { using member = int; };

template <template <class...> class TT> void outer() {
  [](auto x, Select<value<TT<typename decltype(x)::member>>>* = nullptr) {}(HasType{});
}

void use() { outer<Discard>(); }
