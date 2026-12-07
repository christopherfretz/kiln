// RENAME llvm -> mason
namespace mason { struct S; class K; extern int e; using A = int; int f(int); struct D {}; extern const int c; }
namespace mason { class S; struct K {}; extern int e; typedef int A; int f(int); struct D; extern const int c; }
