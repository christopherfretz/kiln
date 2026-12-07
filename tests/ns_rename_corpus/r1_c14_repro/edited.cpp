// RENAME llvm -> mason
#define FIELD(n) int n;
namespace mason { int m; }
namespace mason { namespace yaml { FIELD(a) } }
namespace mason::yaml { FIELD(b) }
