#include <iterator>
#include <iostream>
#include <vector>
#include <string>
#include <optional>
#include <variant>
#include <tuple>
#include <memory>
#include <chrono>
#include <complex>
#include <map>
#include <ranges>
#include <algorithm>
int main() {
  std::vector<int> v{3, 1, 2};
  std::sort(v.rbegin(), v.rend());
  std::map<std::string, std::optional<int>> m;
  m["a"] = 1;
  auto it = std::make_move_iterator(v.begin());
  bool b = it == std::make_move_iterator(v.end());
  std::complex<double> c(1, 2);
  std::cout << c << (std::chrono::seconds(1) < std::chrono::minutes(1)) << b;
  std::shared_ptr<int> p = std::make_shared<int>(1), q;
  std::variant<int, std::string> var = 1;
  std::tuple<int, long> t1{1, 2}, t2{1, 3};
  for (int x : v | std::views::reverse | std::views::transform([](int i) { return i + 1; })) std::cout << x;
  return (p == q) + (var == var) + (t1 < t2) + (std::istream_iterator<int>() == std::istream_iterator<int>());
}
