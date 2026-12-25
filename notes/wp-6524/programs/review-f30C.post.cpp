// move old o::neu
extern "C" int printf(const char*,...);
struct S { enum { A = 1 }; };
namespace o { struct B { friend struct S; }; namespace neu { } }
namespace o::neu { using S::A; }
namespace o { struct S { }; }
int main() { printf("%d ", (int)o::neu::A); }
