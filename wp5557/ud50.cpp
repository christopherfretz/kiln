struct E { int v; };
template<class T> constexpr bool operator==(const T&, const T&) { return true; }
namespace n { constexpr bool operator==(const E&, const E&) { return false; } }
template<class T> constexpr int f() { using n::operator==; struct L { E e; bool operator==(const L&) const = default; }; return L{} == L{} ? 7 : 50; }
static_assert(f<int>() == 50);
