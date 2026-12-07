// RENAME llvm -> mason
namespace other { struct It { int* p; }; struct R { int a[2]; It begin(); It end(); }; }
template<class T> bool operator!=(T a, T b) { return a.p != b.p; }
int& operator*(other::It a) { return *a.p; }
other::It& operator++(other::It& a) { ++a.p; return a; }
namespace mason { bool operator==(other::It, other::It) = delete; }
namespace mason { int sum(other::R& r) { int s = 0; for (int x : r) s += x; return s; } }
