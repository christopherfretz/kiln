// RENAME llvm -> mason
namespace other { struct B {}; }
namespace mason { int m; }
namespace llvm { struct B2 {}; struct W : B2 {}; }
