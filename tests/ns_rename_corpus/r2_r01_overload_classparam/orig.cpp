// RENAME llvm -> mason
namespace mason { struct R {}; int f(const R&); }
namespace llvm { int f(mason::R&); }
