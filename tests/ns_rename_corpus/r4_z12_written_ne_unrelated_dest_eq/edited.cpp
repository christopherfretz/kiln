// RENAME llvm -> mason
namespace other { struct It { int* p; bool operator!=(const It&) const; }; }
namespace mason { struct Q {}; bool operator==(Q, Q); }
namespace mason { bool g(other::It a, other::It b) { return a != b; } }
