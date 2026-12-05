// WP-4564: in a dependent expression, only the braces written by the
// user contribute an inner initializer list to the mangling.
struct Pair { int x; int y; };
struct Wrap { Pair p; int z; };
struct Table { int cells[2][2]; int tail; };

template<class T> auto flat(T) -> decltype(Wrap{1, 2, 3}, T{}) { return {}; }
template<class T> auto nested(T) -> decltype(Wrap{{1, 2}, 3}, T{}) { return {}; }
template<class T> auto mixed(T) -> decltype(Table{{1, 2, 3, 4}, 5}, T{}) { return {}; }
template<class T> auto allocate(T) -> decltype(new Wrap{1, 2, 3}, T{}) { return {}; }

int use() { return flat(1) + nested(1) + mixed(1) + allocate(1); }
