// N2. Rejected on main today: "expression contains unexpanded parameter pack 'Ts'". clang 22 / 19 accept.
struct S { static constexpr bool v = true; };
template<class... Ts> constexpr bool f() { return (([](Ts *) requires (Ts::v) { return 1; }((Ts *)nullptr) == 1) && ...); }
static_assert(f<S, S>());
