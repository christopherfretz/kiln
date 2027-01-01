#include <iostream>
template<class T> static constexpr int f(T x) { return x; }
namespace lib {
class Sink;
enum Mode { A = f(2) };
}
