// N2. Right on main today only because the clause is not checked; part A alone would reject it.
struct S { static constexpr bool v = true; };
template<class... Ts> int e(Ts *...) requires (([](Ts *) requires (Ts::v) { return 1; }((Ts *)nullptr) == 1) && ...);
int a = e((S *)nullptr, (S *)nullptr);
