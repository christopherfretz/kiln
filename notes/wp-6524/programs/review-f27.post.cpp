// move old neu
extern "C" int printf(const char*,...);
namespace neu { namespace detail { inline int f(int) { return 1; } } }
namespace neu { using neu::detail::f; namespace neu { namespace detail { inline int f(int) { return 2; } } } }
namespace neu { using neu::detail::f; }
int main() { printf("%d ", neu::f(1)); }

