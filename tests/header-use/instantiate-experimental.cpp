// Explicit instantiations compile every member of the templates, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: ok
#include <cstdio>
#include <experimental/optional>
#include <experimental/string_view>
#include <experimental/propagate_const>
#include <memory>
#include <experimental/memory>
#include <experimental/scope>
#include <experimental/iterator>
#include <string>
#include <experimental/timer>
template class std::experimental::optional<int>;
template class std::experimental::basic_string_view<char>;
template class std::experimental::propagate_const<std::unique_ptr<int>>;
template class std::experimental::observer_ptr<int>;
template class std::experimental::unique_resource<int, void (*)(int)>;
template class std::experimental::ostream_joiner<std::string>;
template class std::experimental::shared_ptr<int[]>;
template class std::experimental::net::basic_waitable_timer<std::chrono::steady_clock>;
int main() { puts("ok"); }
