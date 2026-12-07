// RENAME llvm -> mason
using size_t = decltype(sizeof 0); void* operator new(size_t, void* p) noexcept;
namespace mason { int m; }
namespace mason { void f(void* buf) { new (buf) int(1); } }
