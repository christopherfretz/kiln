// [dcl.link]/2, [basic.lookup.unqual]: a header with C++ declarations included
// inside `extern "C" { }`. Definitions of its classes' and namespaces' members
// in the source file find the overload that a using-directive brings in, not
// only the header's (WP-5997).
//@ expect: run
//@ std: c++20
#ifdef __cplusplus
extern "C" {
#endif
#include "Inputs/header-in-block.h"
#ifdef __cplusplus
}
#endif
namespace util { inline int scale(double) { return 2; } }
using namespace util;

Handle::Handle() : width(scale(1.5)) {}
int Handle::size() { return scale(1.5); }
int Handle::limit = scale(1.5);
int legacy::Handle::size() { return scale(1.5); }
int legacy::open() { return scale(1.5); }
int legacy::limit = scale(1.5);

int main() {
  int n = 0;
  int r[] = {Handle().width, Handle().size(), Handle::limit,
             legacy::Handle().size(), legacy::open(), legacy::limit};
  for (int x : r) {
    ++n;
    if (x != 2) return n;
  }
  return 0;
}
