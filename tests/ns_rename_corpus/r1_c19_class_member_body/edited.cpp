// RENAME llvm -> mason
constexpr int hh = 1;
namespace mason { constexpr int hh = 2; }
namespace mason { struct X { static constexpr int get() { return hh; } }; }
static_assert(mason::X::get() == 1);
