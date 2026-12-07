// RENAME llvm -> mason
namespace std { struct strong_ordering { int v; static const strong_ordering less, equal, greater; constexpr friend bool operator<(strong_ordering a, int) { return a.v < 0; } }; constexpr strong_ordering strong_ordering::less{-1}, strong_ordering::equal{0}, strong_ordering::greater{1}; }
namespace mason { struct S {}; constexpr bool operator<(const S&, const S&) { return true; } }
namespace mason { constexpr std::strong_ordering operator<=>(mason::S&, mason::S&) { return std::strong_ordering::greater; } }
constexpr bool probe() { mason::S a, b; return a < b; }
static_assert(probe());
