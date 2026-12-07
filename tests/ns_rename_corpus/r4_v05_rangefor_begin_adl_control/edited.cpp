// RENAME llvm -> mason
namespace other { struct R { int a[2]; }; int* begin(R& r) { return r.a; } int* end(R& r) { return r.a + 2; } }
namespace mason { int* begin(other::R&) = delete; int* end(other::R&) = delete; }
namespace mason { int sum(other::R& r) { int s = 0; for (int x : r) s += x; return s; } }
