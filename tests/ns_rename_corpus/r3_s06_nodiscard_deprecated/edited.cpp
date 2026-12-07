// RENAME llvm -> mason
namespace mason { [[nodiscard]] int f(); int g(); }
namespace mason { int f(); [[deprecated]] int g(); }
