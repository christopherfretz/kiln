#include <bits/stdc++.h>
// Keys that read library parts and typedef-names from user patterns: every account must be kept.
template <class T, T V_> struct IC { static constexpr T value = V_; };
#define KEY(n, ...) template <class T> using P##n = IC<long long, (__VA_ARGS__) + 0 * sizeof(T)>; using p##n = P##n<int>;
typedef std::vector<int>::iterator It; using Str = std::string; using Sec = std::chrono::seconds; using I64 = std::int64_t;
typedef std::map<std::string, std::vector<int>> M; using Ms = std::chrono::milliseconds; using SV = std::string_view;
enum class Color : std::uint16_t { red, green }; enum Plain { pl0, pl1 = sizeof(Str) };
constexpr auto c1 = std::chrono::duration_cast<Sec>(Ms(1500)).count(); constexpr int c2 = std::max(3, 4); constexpr std::size_t c3 = std::tuple_size_v<std::tuple<int, Str>>;
constexpr std::array<int, 3> arr{1, 2, 3}; constexpr SV sv = "hello"; inline constexpr int c4 = std::numeric_limits<short>::digits;
KEY(1, std::max(1, 2)) KEY(2, std::numeric_limits<int>::max()) KEY(3, SV("ab").size()) KEY(4, std::array<int, 3>{}.size())
KEY(5, Sec(3).count()) KEY(6, std::tuple_size_v<std::tuple<It, Str>>) KEY(7, std::is_same_v<I64, long>) KEY(8, std::min({1, 2, 3}))
KEY(9, std::popcount(5u)) KEY(10, std::gcd(4, 6)) KEY(11, std::clamp(5, 1, 3)) KEY(12, sizeof(It)) KEY(13, sizeof(Str)) KEY(14, sizeof(M))
KEY(15, sizeof(Sec)) KEY(16, alignof(I64)) KEY(17, sizeof(std::underlying_type_t<Color>)) KEY(18, sizeof(Color::red == Color::green))
KEY(19, c1) KEY(20, c2) KEY(21, c3) KEY(22, arr[1]) KEY(23, sv.size()) KEY(24, c4) KEY(25, pl1) KEY(26, sizeof(+pl1))
KEY(27, std::chrono::duration_cast<Sec>(Ms(2500)).count()) KEY(28, std::variant_size_v<std::variant<int, Str>>)
KEY(29, sizeof(std::size_t)) KEY(30, sizeof(std::ptrdiff_t)) KEY(31, sizeof(std::streamsize)) KEY(32, sizeof(std::wstring::value_type))
KEY(33, sizeof(std::chrono::system_clock::rep)) KEY(34, sizeof(std::ios_base::fmtflags)) KEY(35, sizeof(std::memory_order))
KEY(36, std::string::npos == SV::npos) KEY(37, std::dynamic_extent == std::size_t(-1)) KEY(38, static_cast<std::underlying_type_t<Color>>(Color::green))
KEY(39, std::is_nothrow_move_constructible_v<Str>) KEY(40, std::ranges::range<M>) KEY(41, std::numeric_limits<I64>::digits10)
KEY(42, std::ratio_less<std::milli, std::ratio<1>>::value) KEY(43, std::bit_width(255u)) KEY(44, std::midpoint(2, 6)) KEY(45, std::char_traits<char>::length("abc"))
