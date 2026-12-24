// kiln++ -std=c++20 reference-template-dtor.cpp && ./a.out      (-fclang-compat=22 and 19)
// clang 22, clang 19 and g++ 14: "RD main end ~RD"; main (27ffcc88e): undefined reference to `G::~G()'.
// The braces of the variable template bind the reference to a temporary G; its implicit destructor is
// registered but not defined. `G &&a = G{};` and a user-provided constructor of G are right.
extern "C" int printf(const char *, ...);
struct RD { int v; RD(int) : v(0) { printf("RD "); } ~RD() { printf("~RD "); } };
struct G { RD f = 1; };
template <class T> G &&a{};
int main() { printf("main "); (void)&a<int>; printf("end "); }
