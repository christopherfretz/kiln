#include <compare>
namespace a { struct L {}; struct X { operator bool() const; }; X operator<=>(const L&, const L&); bool lt(L x, L y) { return x < y; } bool ge(L x, L y) { return x >= y; } }
namespace b { struct L {}; struct X {}; X operator<=>(const L&, const L&); bool lt(L x, L y) { return x < y; } }
namespace c { struct L {}; void operator<=>(const L&, const L&); bool lt(L x, L y) { return x < y; } }
