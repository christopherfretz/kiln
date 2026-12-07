// RENAME llvm -> mason
namespace other { struct B {}; }
namespace mason { int m; }
namespace mason { struct W : other::B {}; }
