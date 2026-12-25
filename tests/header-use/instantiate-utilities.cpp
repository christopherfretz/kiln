// Explicit instantiations compile every member of the templates, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: ok
#include <cstdio>
#include <utility>
#include <string>
#include <tuple>
#include <optional>
#include <variant>
#include <expected>
#include <complex>
template class std::pair<int, std::string>;
template class std::tuple<int, std::string, double>;
template class std::tuple<int>;
template class std::optional<int>;
template class std::optional<std::string>;
template class std::variant<int, std::string>;
template class std::expected<int, std::string>;
template class std::expected<void, int>;
template class std::unexpected<int>;
template class std::complex<double>;
template class std::complex<int>;
int main() { puts("ok"); }
