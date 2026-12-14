#include <bits/stdc++.h>
// Typedef-heavy user code over library types: every key here must keep its account.
typedef std::vector<int>::iterator It; using Str = std::string; using Sec = std::chrono::seconds;
typedef std::map<std::string, std::vector<int>> M; using sz = std::size_t; using I64 = std::int64_t;
typedef std::uint_least16_t U16; using Ms = std::chrono::duration<I64, std::milli>;
using TP = std::chrono::time_point<std::chrono::system_clock, Ms>;
typedef std::unique_ptr<M> UP; using Opt = std::optional<Str>; using Var = std::variant<It, Str, Sec, I64>;
using Tup = std::tuple<It, Str, Sec, U16>; using Fn = std::function<I64(Str const &, Sec)>;
enum class Color : U16 { red, green }; enum Plain { p0, p1 = sizeof(Str) };
typedef std::underlying_type_t<Color> ColorU; using Common = std::common_type_t<Sec, Ms>;
using Cond = std::conditional_t<std::is_integral_v<I64>, Str, M>; typedef decltype(std::declval<M &>().begin()) MIt;
template <class T> struct Use { It a; Str b; Sec c; M d; T t; Color e; Plain f; ColorU g; };
template <class T> using Vec = std::vector<T>; template <class T> using Ptr = std::shared_ptr<T>;
template <class T> constexpr sz size_of = sizeof(T);
constexpr sz s1 = size_of<Use<int>> + size_of<Use<It>> + size_of<Var> + size_of<Tup> + size_of<Fn> + size_of<UP> + size_of<Opt>;
static_assert(std::is_same_v<ColorU, unsigned short> && std::is_same_v<Common, Ms> && std::is_same_v<Cond, Str>);
static_assert(std::is_nothrow_move_constructible_v<Use<Str>> && std::tuple_size_v<Tup> == 4 && std::variant_size_v<Var> == 4);
constexpr auto c1 = std::chrono::duration_cast<Sec>(Ms(1500)).count(); constexpr int c2 = +p1; constexpr auto c3 = static_cast<ColorU>(Color::green);
Vec<Ptr<M>> g1; Use<Vec<Str>> g2; std::array<Tup, sizeof(MIt)> g3; std::pair<TP, Common> g4;
I64 f1(Str const &s, Sec d = Sec(c1)) { return static_cast<I64>(s.size()) + d.count() + c2 + c3; }
template <class T> auto f2(T const &t) -> std::enable_if_t<std::is_arithmetic_v<T>, Common> { return Common(t); }
int main() { M m; m["a"].push_back(1); MIt it = m.begin(); Fn fn = f1; Var v = Str("x"); std::visit([](auto const &) {}, v);
  auto r = std::ranges::max(it->second); std::sort(it->second.begin(), it->second.end(), std::greater<>());
  return static_cast<int>(fn(std::to_string(r), Sec(2)) + f2(3).count() + std::get<3>(Tup{}) + g1.size()); }
