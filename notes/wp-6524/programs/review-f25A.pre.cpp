// move o::old neu
extern "C" int printf(const char*,...);
enum class E { A = 1 }; constexpr int C = 7;
namespace o { namespace z { enum class E { C = 2 }; } }
namespace neu { using o::z::E; using enum ::E; }
namespace o::old { using enum E; }
namespace o { using namespace z; }
namespace neu { inline int g() { return (int)C; } }
int main() { printf("%d ", neu::g()); }
