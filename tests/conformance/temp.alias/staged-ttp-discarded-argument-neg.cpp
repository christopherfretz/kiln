// [temp.alias]/3, [temp.deduct.general]/8. A variable template-id can
// select its specialization before the alias argument's written type is
// valid. Substitution into the generic lambda must still check that type.
//@ std: c++20
//@ expect: compile-fail
//@ diag: 15:3 error "no matching function for call to object of type"
//@ diag: 18:15 note "in instantiation of function template specialization 'check<Discard>' requested here"
//@ diag: 15:3 note "no type named 'member' in 'NoType'"

template <class> using Discard = int;
template <class> constexpr bool value = false;
template <bool> struct Select {};
struct NoType {};
template <template <class...> class TT> void check() {
  [](auto x, Select<value<TT<typename decltype(x)::member>>>* = nullptr) {}(NoType{});
}

template void check<Discard>();
