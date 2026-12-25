// move old neu
extern "C" int printf(const char*,...);
namespace old { namespace detail { inline int f(int) { return 1; } } }
namespace neu { using old::detail::f; namespace neu { namespace detail { inline int f(int) { return 2; } } } }
namespace old { using old::detail::f; }
int main() { printf("%d ", old::f(1)); }

