#include <utility>
#include <string>
#include <type_traits>
#include <vector>
struct A { int x; };
std::pair<int, std::string> mk(int a, const char* s) { return {a, s}; }
std::pair<long, std::string> conv(std::pair<int, const char*> p) { return p; }
template<class T> void sink(T&& t) { A a{}; (void)std::forward<T>(t); (void)a; }
void use() { std::string s = "x"; s += "y"; sink(s); sink(1); auto p = std::make_pair(1, s); (void)p; std::vector<std::string> v; v.emplace_back("z"); }
