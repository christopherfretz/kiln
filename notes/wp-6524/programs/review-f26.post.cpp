// move old neu
extern "C" int printf(const char*,...);
struct S { enum E { A = 1 }; };
namespace n { struct S { enum E { A = 2 }; }; }
namespace m { using ::S; using namespace n; }
namespace neu { using ::S::A; using namespace m; }
namespace neu { using S::A; }
int main() { printf("%d ", (int)neu::A); }

