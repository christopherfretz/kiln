// Explicit instantiations compile every member of the templates, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: ok
#include <cstdio>
#include <locale>
#include <codecvt>
template class std::num_get<char>;
template class std::num_put<char>;
template class std::time_get<char>;
template class std::money_get<char>;
template class std::money_put<char>;
template class std::wstring_convert<std::codecvt_utf8<wchar_t>>;
template class std::wbuffer_convert<std::codecvt_utf8<wchar_t>>;
int main() { puts("ok"); }
