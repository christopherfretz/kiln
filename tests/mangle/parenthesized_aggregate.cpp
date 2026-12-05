// WP-4582: resolved parenthesized aggregates in dependent expressions.
struct Pair { int x, y; };
struct Wide { int x, y; long tail = 9; };
struct ArrayHead { int values[2]; int tail; };
union Choice { int x; long y; };

template<class T> auto pair(T) -> decltype(Pair(1, 2), T{}) { return {}; }
template<class T> auto filled(T) -> decltype(Wide(1, 2), T{}) { return {}; }
template<class T> auto nested(T) -> decltype(ArrayHead({1, 2}, 3), T{}) { return {}; }
template<class T> auto choice(T) -> decltype(Choice(1), T{}) { return {}; }
template<class T> auto allocate(T) -> decltype(new Pair(1, 2), T{}) { return {}; }
template<int N, class T> auto value(T) -> decltype(Pair(N, 2), T{}) { return {}; }
template<class T> auto unresolved(T) -> decltype(T(1, 2), 0) { return 0; }

void use() {
    pair(0);
    filled(0);
    nested(0);
    choice(0);
    allocate(0);
    value<1>(0);
    unresolved(Pair{});
}
