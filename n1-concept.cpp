// N1. Rejected on main today with an internal error text; all others accept.
struct S { static constexpr bool v = true; };
template<class T> concept C = requires(T t) { [](T *) requires (decltype(t)::v) { return 1; }((T *)nullptr); };
static_assert(C<S>);
