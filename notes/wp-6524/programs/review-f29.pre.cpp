// move old neu
extern "C" int printf(const char*,...);
enum class E { E = 1, B };
namespace neu { using enum ::E; }
namespace old { using enum E; }
int main() { printf("%d ", (int)old::E); }

