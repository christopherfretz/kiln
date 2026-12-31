#include <utility>
namespace lib {
static struct { int n; } one;
static struct { int n; } two;
int f() { return std::move(one).n + std::move(two).n; }
}
