// RENAME llvm -> mason
namespace mason { struct T { int v; }; }
namespace mason { template<class U> constexpr int operator+(U&, U&) { return 2; } }
constexpr int operator+(const mason::T&, const mason::T&) { return 1; }
constexpr int probe() { mason::T x{0}, y{0}; return x + y; }
static_assert(probe() == 1);
