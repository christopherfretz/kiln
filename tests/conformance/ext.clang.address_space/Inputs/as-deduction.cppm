export module as_deduction;

#define AS1 __attribute__((address_space(1)))
AS1 int v;
auto g1 = v;
auto &r1 = v;
auto *p1 = &v;

export constexpr int n = __is_same(decltype(g1), int) ? 1 : 2;
export constexpr int nr = __is_same(decltype(r1), AS1 int &) ? 1 : 2;
export constexpr int np = __is_same(decltype(p1), AS1 int *) ? 1 : 2;

export template <class T> struct Id { using type = T; };
export template <class T> Id<T> ded(T);
export AS1 int ev;
