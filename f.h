// One type, two compilers: is `Fn` trivially copyable? g++ 13, 14, 16.1 and clang++ 19, 22 say no
// (its deleted copy assignment would be non-trivial), kiln++ says yes. std::function stores by that answer.
#include <functional>
#include <utility>
struct Fn {
  const std::pair<int, int> c;
  Fn(int i) : c(i, 0) {}
  int operator()() const { return c.first; }
};
inline std::function<int()> make(int i) { return Fn(i); }
std::function<int()> make_a(int);
std::function<int()> make_b(int);
int use_a(const std::function<int()> &);
int use_b(const std::function<int()> &);
