// move old neu
extern "C" int printf(const char*,...);
enum class E { Z = 9 }; enum class E$1 { A = 1 }; constexpr int C = 7;
namespace neu { using enum ::E$1; enum class E$1 { C = 3 }; }
namespace neu { using enum E$1; }
namespace neu { inline int g() { return (int)C; } }
int main() { printf("%d ", neu::g()); }

