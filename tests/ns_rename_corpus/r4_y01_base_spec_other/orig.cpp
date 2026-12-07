// RENAME llvm -> mason
namespace other { struct B {}; }
namespace mason { int m; }
namespace llvm { struct W : other::B {}; }
