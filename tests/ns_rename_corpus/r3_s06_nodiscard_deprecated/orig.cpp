// RENAME llvm -> mason
namespace mason { [[nodiscard]] int f(); int g(); }
namespace llvm { int f(); [[deprecated]] int g(); }
