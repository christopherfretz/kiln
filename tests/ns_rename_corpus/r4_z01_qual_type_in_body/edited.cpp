// RENAME llvm -> mason
namespace other { struct B {}; }
namespace mason { int m; }
namespace mason { void f() { other::B b; (void)b; } }
