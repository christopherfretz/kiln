#include <concepts>
namespace old { struct X { X() = default; X(int); int v; }; }
template <std::movable T> int f(T) { return 1; }
int main() { return f(old::X{}); }
