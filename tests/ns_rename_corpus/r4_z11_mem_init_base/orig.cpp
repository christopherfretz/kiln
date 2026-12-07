// RENAME llvm -> mason
namespace other { struct B { B(int); }; }
namespace mason { int m; }
namespace llvm { struct W : other::B { W() : other::B(1) {} }; }
