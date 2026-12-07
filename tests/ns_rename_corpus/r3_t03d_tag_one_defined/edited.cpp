// RENAME llvm -> mason
namespace mason { struct T { int a; }; void f(T*); }
namespace mason { struct T; void f(T*) {} }
