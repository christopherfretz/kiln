export module redeclared_parts:b;
import :a;
extern "C++" {
namespace n {
int f(int, int b = 5) { return b; }
int f(long) { return 2; }
} // namespace n
int B::m(int, int b = 5) { return b; }
int B::m(long) { return 2; }
}
