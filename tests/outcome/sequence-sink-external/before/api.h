template<class T> constexpr int f(T x) { return x; }
namespace lib {
class Sink;
enum Mode { A = f(2) };
}
