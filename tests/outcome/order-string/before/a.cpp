#include <string>
namespace old {
unsigned long size(std::string& s) { return s.size(); }
std::string join(const std::string& a) {
  std::string r = a + "x";
  r += 'c';
  r.append(a, 0, 2);
  return r.substr(1);
}
}
