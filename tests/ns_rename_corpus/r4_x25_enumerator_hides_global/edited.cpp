// RENAME llvm -> mason
constexpr int A = 5;
namespace mason { enum E : int; }
namespace mason { enum E : int { A }; }
namespace mason { static_assert(A == 5); }
