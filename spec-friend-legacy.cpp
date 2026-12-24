#include "dep.h"
namespace legacy { struct E { int v; }; }
constexpr int x = sizeof(touch(legacy::E{}));
template <> int probe<int>() { n = 50; return 1; }
int main() { return n; }
