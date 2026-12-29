#include <map>
#include <memory>
#include <string>
#include <vector>
namespace app {
int find(std::map<std::string, int>& m) {
  m["a"] = 1;
  auto it = m.find("b");
  return it == m.end() ? 0 : it->second;
}
int last(std::vector<int>& v) {
  v.push_back(1);
  return v.back();
}
int shared(int x) { return *std::make_shared<int>(x) + *std::make_unique<int>(x); }
}
