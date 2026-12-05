// WP-4581 [expr.type.conv] Preserve the written type of a braced
// std::initializer_list expression in a dependent return type.
using Size = decltype(sizeof(0));

namespace std {
template<class E> class initializer_list {
  const E* elements;
  Size count;
public:
  constexpr initializer_list() : elements(nullptr), count(0) {}
  constexpr Size size() const { return count; }
  constexpr const E* begin() const { return elements; }
};
}

template<class T> auto fixed() -> decltype((void)sizeof(T), std::initializer_list<int>{1,2,3}) { return {}; }
template auto fixed<char>() -> std::initializer_list<int>;

template<int N> auto typed() -> decltype(std::initializer_list<int>{N,2,3}.size()) { return 0; }
template auto typed<7>() -> Size;

template<int N> auto nested() -> decltype(std::initializer_list<std::initializer_list<int>>{{N,2},{3}}.size()) { return 0; }
template auto nested<7>() -> Size;

template<class T> auto dependent() -> decltype(std::initializer_list<T>{1,2}.size()) { return 0; }
template auto dependent<int>() -> Size;

Size visit(std::initializer_list<int>);
template<int N> auto implicit() -> decltype(visit({N,2})) { return 0; }
template auto implicit<7>() -> Size;

template<class T> auto empty() -> decltype((void)sizeof(T), std::initializer_list<int>{}.size()) { return 0; }
template auto empty<char>() -> Size;

template<int N> auto parenthesized() -> decltype(std::initializer_list<int>({N,2}).size()) { return 0; }
template auto parenthesized<7>() -> Size;

template<int N> auto allocate() -> decltype(new std::initializer_list<int>{N,2}) { return nullptr; }
template auto allocate<7>() -> std::initializer_list<int>*;

template<int N> constexpr int first_element() {
  auto list = std::initializer_list<int>{N, 2, 3};
  return list.begin()[0];
}
static_assert(first_element<7>() == 7);

struct Pair { int x, y; };
struct Wrap { Pair pair; int z; };
template<int N> auto aggregate_elements()
    -> decltype(std::initializer_list<Wrap>{{N, 2, 3}}.size()) { return 0; }
template auto aggregate_elements<7>() -> Size;
