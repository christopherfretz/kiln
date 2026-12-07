// RENAME llvm -> mason
namespace std { struct strong_ordering { signed char v; static const strong_ordering less, equal, greater; friend constexpr bool operator==(strong_ordering a, strong_ordering b) { return a.v == b.v; } friend constexpr bool operator==(strong_ordering a, decltype(nullptr)) { return a.v == 0; } friend constexpr bool operator<(strong_ordering a, decltype(nullptr)) { return a.v < 0; } friend constexpr bool operator<(decltype(nullptr), strong_ordering a) { return 0 < a.v; } }; inline constexpr strong_ordering strong_ordering::less{-1}, strong_ordering::equal{0}, strong_ordering::greater{1}; }
namespace other { struct E { int v; }; }
bool operator==(other::E, other::E) { return true; }
bool operator<(other::E, other::E) { return false; }
namespace mason { std::strong_ordering operator<=>(other::E, other::E) = delete; }
namespace mason { struct W { other::E m; std::strong_ordering operator<=>(const W&) const = default; }; std::strong_ordering use(const W& a) { return a.operator<=>(a); } }
