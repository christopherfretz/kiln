// move old neu
extern "C" int printf(const char*,...);
typedef struct S { enum { A = 1 }; } S; namespace neu { }
namespace old { using S::A; }
int main() { printf("%d ", (int)old::A); }
