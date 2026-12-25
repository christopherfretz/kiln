// A program that uses <future> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 3 4 10
//@ stdout: 1
#include <cstdio>
#include <future>
int main() {
  auto a = std::async(std::launch::async, [] { return 3; });
  std::promise<int> q;
  auto f = q.get_future().share();
  q.set_value(4);
  std::packaged_task<int(int)> t([](int i) { return i * 2; });
  auto g = t.get_future();
  t(5);
  printf("%d %d %d\n", a.get(), f.get(), g.get());
  try {
    std::promise<int> z;
    auto y = z.get_future();
    {
      auto k = std::move(z);
    }
    y.get();
  } catch (std::future_error &e) {
    printf("%d\n", (int)(e.code() == std::future_errc::broken_promise));
  }
}
