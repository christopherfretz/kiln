#include <type_traits>
#include <ranges>
#include <memory>
#include <tuple>
#include <functional>
#include <vector>
#include <string>
#include <optional>
#include <variant>
#include <algorithm>
struct W { int k; std::string s; bool operator==(const W&) const = default; };
int run() {
  std::vector<W> v{{2, "b"}, {1, "a"}};
  std::sort(v.begin(), v.end(), [](const W& a, const W& b) { return a.k < b.k; });
  auto t = std::make_tuple(1, std::string("x"), 2.0);
  std::optional<W> o = v.front();
  std::variant<int, std::string> var = std::get<1>(t);
  std::function<int(int)> f = [&](int x) { return x + v.size(); };
  auto p = std::make_unique<W>(*o);
  std::shared_ptr<W> sp = std::move(p);
  int n = 0;
  for (int k : v | std::views::transform([](const W& w) { return w.k; }) | std::views::filter([](int k) { return k > 0; })) n += k;
  std::visit([&](auto&& x) { n += sizeof(x); }, var);
  return f(n) + (o == std::optional<W>{} ? 0 : 1) + std::get<0>(t) + sp->k;
}

