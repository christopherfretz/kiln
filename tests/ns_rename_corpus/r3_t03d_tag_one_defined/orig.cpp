// RENAME llvm -> mason
namespace mason { struct T { int a; }; void f(T*); }
namespace llvm { struct T; void f(T*) {} }
