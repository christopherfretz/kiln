#include <experimental/simd>
namespace s = std::experimental; int main() { s::native_simd<float> a = 2; return (int)s::reduce(a) > 0 ? 0 : 1; }
