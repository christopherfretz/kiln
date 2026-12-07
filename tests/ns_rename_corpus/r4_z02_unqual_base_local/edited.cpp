// RENAME llvm -> mason
namespace other { struct B {}; }
namespace mason { int m; }
namespace mason { struct B2 {}; struct W : B2 {}; }
