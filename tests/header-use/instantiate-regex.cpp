// Explicit instantiations compile every member of the templates, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: ok
#include <cstdio>
#include <regex>
template class std::basic_regex<char>;
template class std::match_results<const char *>;
template class std::sub_match<const char *>;
template class std::regex_iterator<const char *>;
template class std::regex_token_iterator<const char *>;
int main() { puts("ok"); }
