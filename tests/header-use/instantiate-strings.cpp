// Explicit instantiations compile every member of the templates, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: ok
#include <cstdio>
#include <string>
#include <memory_resource>
#include <string_view>
template class std::basic_string<char>;
template class std::basic_string<wchar_t>;
template class std::basic_string<char8_t>;
template class std::basic_string<char32_t>;
template class std::basic_string<char, std::char_traits<char>,
                                 std::pmr::polymorphic_allocator<char>>;
template class std::basic_string_view<char>;
int main() { puts("ok"); }
