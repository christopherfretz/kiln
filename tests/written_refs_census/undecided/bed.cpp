// The bed of WP-6544: a unit that makes library templates look up names for class, class template and scalar arguments.
// count.py beside it counts which of the lookups' accounts stay uncertified. It is a measuring input, not a test:
// no baseline is recorded for it.
#include <algorithm>
#include <chrono>
#include <format>
#include <memory>
#include <ostream>
#include <ranges>
#include <tuple>
#include <utility>
#include <vector>

namespace bed {
struct Point {
  int x, y;
  bool operator==(const Point &) const = default;
};
template <typename T> struct Box {
  T value;
  Box() = default;
  Box(T v) : value(v) {}
  Box(const Box &) = default;
  Box &operator=(const Box &) = default;
};
struct Stream : std::ostream {
  using std::ostream::ostream;
};
struct Tag {};
template <typename S> S &operator<<(S &s, const Tag &) { return s; }
std::ostream &operator<<(std::ostream &s, const Point &p) { return s << p.x << p.y; }
template <typename T> std::ostream &operator<<(std::ostream &s, const Box<T> &b) { return s << b.value; }
struct Close {
  void operator()(Point *p) const { delete p; }
};
enum class Color { red, green };

// <ostream>: the inserter for rvalue streams
void streams(std::streambuf *b, std::ostream &os) {
  Stream(b) << Tag() << 1;
  Stream(b) << Point{1, 2} << Box<int>(3) << "text" << 'c';
  os << Tag() << Point{1, 2} << Box<long>(4);
}

// <tuple> and <utility>: conversions between element types
std::tuple<int, long> two(short a, int b) {
  std::tuple<int, long> t(a, b);
  std::tuple<short, int> s(a, b);
  std::tuple<int, long> u(s);
  t = u;
  t = s;
  std::tuple<int, long> v(std::move(s));
  std::pair<short, int> p(a, b);
  std::tuple<int, long> w(p);
  std::tuple<Box<int>, Point> x(a, Point{1, 2});
  std::tuple<Box<int>, Point> y(x), z;
  std::tuple<int, long, Box<int>> three(a, b, 5), four(three);
  std::tuple<const Point &, int &> r = std::forward_as_tuple(std::get<1>(x), std::get<0>(t));
  auto c = std::tuple_cat(t, u, std::make_tuple(1.5));
  std::tie(a, b) = std::make_pair(short(1), 2);
  return a < b ? t : v;
}
std::pair<long, Box<int>> pairs(int a, short b) {
  std::pair<int, short> p(a, b);
  std::pair<long, int> q(p), r(std::move(p));
  std::pair s{a, Box<int>(b)};
  std::pair t{Point{1, 2}, std::vector<Box<int>>()};
  q = p;
  std::vector<std::pair<Point, Box<int>>> v;
  v.push_back({Point{1, 2}, 3});
  v.emplace_back(Point{1, 2}, 4);
  return {q.first, s.second};
}

// <memory>
std::unique_ptr<Point, Close> owner() {
  std::unique_ptr<Point, Close> p(new Point{1, 2});
  std::unique_ptr<Point[]> a = std::make_unique<Point[]>(3);
  std::unique_ptr<Box<int>> b = std::make_unique<Box<int>>(3);
  std::unique_ptr<const Box<int>> c = std::move(b);
  p = std::unique_ptr<Point, Close>(new Point{3, 4});
  return p;
}
std::shared_ptr<Point> shared() {
  std::shared_ptr<Point> p = std::make_shared<Point>(1, 2);
  std::shared_ptr<int[]> a = std::make_shared<int[]>(4);
  std::shared_ptr<char[]> d = std::allocate_shared<char[]>(std::allocator<char>(), 4);
  std::shared_ptr<int[3]> e = std::make_shared<int[3]>();
  std::shared_ptr<const Point> q = p;
  std::weak_ptr<Point> w = p;
  std::shared_ptr<Point> r = owner();
  return w.lock();
}

// <ranges> and the algorithms over ranges
long ranges(std::vector<int> &v, std::vector<Point> &p, std::vector<Box<int>> &b) {
  namespace r = std::ranges;
  namespace vw = std::views;
  r::sort(v);
  r::sort(p, {}, &Point::x);
  auto it = r::find(v, 3);
  auto pt = r::find(p, Point{1, 2});
  auto sub = r::equal_range(v, 3);
  r::copy(v, v.begin());
  r::for_each(b, [](Box<int> &x) { x.value++; });
  std::sort(v.begin(), v.end());
  std::copy(p.begin(), p.end(), p.begin());
  long s = r::distance(v) + (it - v.begin()) + (pt - p.begin()) + sub.size();
  for (int i : v | vw::filter([](int i) { return i > 1; }) | vw::transform([](int i) { return i * 2; }) | vw::take(3))
    s += i;
  for (auto &&x : vw::reverse(p))
    s += x.x;
  for (long i : vw::iota(1L, 5L))
    s += i;
  return s;
}

// <chrono>
long times(std::chrono::milliseconds m) {
  using namespace std::chrono;
  seconds s = duration_cast<seconds>(m);
  nanoseconds n = s + m;
  auto t = system_clock::now() + n;
  auto d = time_point_cast<minutes>(t) - floor<hours>(t);
  return n.count() + d.count() + (m < s) + hours(s.count() > 1).count();
}

// <format>
std::string text(int i, double d, const std::string &s, std::string_view v, Color c) {
  std::string r = std::format("{} {:x} {} {}", i, 3u, d, s);
  std::format_to(std::back_inserter(r), "{} {} {} {}", v, 'c', true, static_cast<int>(c));
  std::format_to_n(r.begin(), 3, "{:>{}}", i, 5);
  return r + std::format("{}", static_cast<const void *>(&i)) + std::format("{} {}", 1LL, "x");
}
} // namespace bed
