// RENAME llvm -> mason
namespace mason { int a; }
namespace L = llvm;
using namespace mason;
int *pa = &L::a;
