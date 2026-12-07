// RENAME llvm -> mason
namespace other { struct B {}; }
namespace mason { int m; }
namespace llvm { void f() { other::B b; (void)b; } }
