// RENAME llvm -> mason
namespace mason { struct R {}; int f(const R&); }
namespace mason { int f(mason::R&); }
