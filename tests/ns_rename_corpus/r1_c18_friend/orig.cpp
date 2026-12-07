// RENAME llvm -> mason
namespace mason { struct S { friend constexpr int fr(S) { return 1; } }; }
namespace llvm { constexpr int fr(mason::S) { return 2; } }
