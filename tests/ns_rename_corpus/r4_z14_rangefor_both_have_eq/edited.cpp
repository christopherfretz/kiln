// RENAME llvm -> mason
namespace other { struct It { int* p; bool operator!=(const It&) const; int& operator*() const; It& operator++(); }; struct R { It begin(); It end(); }; }
namespace mason { struct Q {}; bool operator==(Q, Q); }
namespace mason { struct P {}; bool operator==(P, P); int sum(other::R& r) { int s = 0; for (int x : r) s += x; return s; } }
