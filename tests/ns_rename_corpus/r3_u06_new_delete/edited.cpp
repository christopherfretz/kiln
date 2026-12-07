// RENAME llvm -> mason
namespace mason { struct X { int a; }; }
namespace mason { void* operator_new_helper(); }
int* p = new int(1);
mason::X* q = new mason::X{};
