// WP-4552: encode designators and the braces actually written in each
// initializer when it appears inside a dependent expression. The array
// cases include both constant and dependent designator operands.
struct Pair { int x; int y; };
struct Wrap { Pair a; };
struct Array { int values[5]; };

template<class T> auto field(T) -> decltype(Pair{.y = 3}, T{}) { return {}; }
template<class T> auto dotted(T) -> decltype(Wrap{.a.y = 3}, T{}) { return {}; }
template<class T> auto braced(T) -> decltype(Wrap{.a = {.y = 3}}, T{}) { return {}; }
template<class T> auto braced_value(T) -> decltype(Wrap{.a = {3}}, T{}) { return {}; }
template<class T> auto direct(T) -> decltype(Pair{.x{3}}, T{}) { return {}; }
template<class T> auto index(T) -> decltype(Array{{[1] = 3}}, T{}) { return {}; }
template<class T> auto range(T) -> decltype(Array{{[1 ... 2] = 3}}, T{}) { return {}; }
template<int I, class T> auto dependent_index(T) -> decltype(Array{{[I] = 3}}, T{}) { return {}; }
template<int L, int R, class T> auto dependent_range(T) -> decltype(Array{{[L ... R] = 3}}, T{}) { return {}; }

template auto field<int>(int) -> int;
template auto dotted<int>(int) -> int;
template auto braced<int>(int) -> int;
template auto braced_value<int>(int) -> int;
template auto direct<int>(int) -> int;
template auto index<int>(int) -> int;
template auto range<int>(int) -> int;
template auto dependent_index<1, int>(int) -> int;
template auto dependent_range<1, 2, int>(int) -> int;
