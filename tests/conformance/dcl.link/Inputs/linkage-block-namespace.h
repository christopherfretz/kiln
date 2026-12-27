// Read by out-of-line-lookup-block-in-other-file-*-run.cpp: `N` is first opened
// inside a linkage specification.
#ifndef LINKAGE_BLOCK_NAMESPACE_H
#define LINKAGE_BLOCK_NAMESPACE_H
extern "C++" {
namespace N { struct InBlock { int f(); }; }
struct S { int f(); };
}
inline int g(int) { return 1; }
#endif
