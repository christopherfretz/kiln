// RENAME llvm -> mason
struct G {};
namespace mason { int m; }
namespace mason { struct W : ::G {}; }
