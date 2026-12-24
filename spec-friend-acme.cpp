#include "dep.h"
namespace acme { struct E { int v; }; }
constexpr int x = sizeof(touch(acme::E{}));
template <> int probe<int>() { n = 50; return 1; }
int main() { return n; }
