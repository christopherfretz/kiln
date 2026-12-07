// RENAME llvm -> mason
#define FIELD(n) int n;
namespace mason { int m; }
namespace llvm { namespace yaml { FIELD(a) } }
namespace llvm::yaml { FIELD(b) }
