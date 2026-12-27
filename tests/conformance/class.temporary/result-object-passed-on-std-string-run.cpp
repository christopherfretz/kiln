// [class.temporary]/4: `f({std::string(p)})` and `std::string{std::string(p)}`
// make one string. kiln destroyed it twice, a double free as soon as the
// text did not fit in the object (WP-5995).
//@ expect: run
//@ std: c++17
//@ stdout: 568
#include <memory>
#include <string>
#include <utility>
const char* text = "a string that does not fit into the small buffer of any library";
struct A { std::string s; };
std::string mk() { return text; }
std::size_t v(std::string s) { return s.size(); }
std::size_t w(const A& a) { return a.s.size(); }
int main() {
  bool k = mk().size() > 9;
  std::size_t n = v({std::string(text)});
  n += v({k ? mk() : std::string("b")});
  auto s = std::string{std::string(text)};
  n += s.size() + w(A{A{std::string(text)}}) + w(A{(A{mk()})});
  auto p = std::unique_ptr<A>{std::unique_ptr<A>(new A{A{mk()}})};
  auto q = std::shared_ptr<A>{(std::make_shared<A>(A{mk()}))};
  n += w(*p) + w(*q) + q.use_count();
  std::string array[2] = {std::string{(mk())}, {std::string(text)}};
  n += array[0].size() + array[1].size();
  __builtin_printf("%zu\n", n);
}
