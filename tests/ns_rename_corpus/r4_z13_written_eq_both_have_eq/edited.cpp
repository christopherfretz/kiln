// RENAME llvm -> mason
namespace other { struct E { int v; bool operator==(const E&) const = default; }; }
namespace mason { struct Q {}; bool operator==(Q, Q); }
namespace mason { struct P {}; bool operator==(P, P); bool g(other::E a) { return a == a; } }
