#include "vfmt.h"
#include <cstdio>
namespace legacy { namespace proj { struct Counter { unsigned long n = 0; void print() const { std::printf(vfmt_count_format(), n); } }; } }
int main() { legacy::proj::Counter c; c.print(); }
