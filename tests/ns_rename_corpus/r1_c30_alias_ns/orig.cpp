// RENAME llvm -> mason
namespace llvm { int a; }
namespace L = llvm;
using namespace llvm;
int *pa = &L::a;
