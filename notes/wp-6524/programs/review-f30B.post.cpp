// move old neu
extern "C" int printf(const char*,...);
namespace opt { template<class T> struct opt { char d[3]; }; } namespace neu { }
namespace neu { using opt::opt; }
int main() { printf("%d ", (int)sizeof(neu::opt<int>)); }
