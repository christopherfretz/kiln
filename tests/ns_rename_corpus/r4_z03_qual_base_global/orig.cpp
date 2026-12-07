// RENAME llvm -> mason
struct G {};
namespace mason { int m; }
namespace llvm { struct W : ::G {}; }
