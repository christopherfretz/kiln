// RENAME llvm -> mason
namespace other { struct B { B(int); }; }
namespace mason { int m; }
namespace mason { struct W : other::B { W() : other::B(1) {} }; }
