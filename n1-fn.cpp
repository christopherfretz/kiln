// N1. Right on main today only because the clause is not checked; part A alone would reject it.
struct S { static constexpr bool v = true; };
template<class T> int d(T *) requires requires(T t) { [](T *) requires (decltype(t)::v) { return 1; }((T *)nullptr); };
int a = d((S *)nullptr);
