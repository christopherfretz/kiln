#ifndef PRIVATE_ADL_MERGED_H
#define PRIVATE_ADL_MERGED_H
namespace n {
struct S { int v; };
inline int g(S s) { return s.v; }
}
#endif
