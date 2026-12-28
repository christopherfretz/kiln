// Explicit instantiations compile every member of the templates, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: ok
#include <cstdio>
#include <functional>
#include <string>
template class std::function<int(int)>;
template class std::move_only_function<int(int)>;
template class std::move_only_function<int(int) const noexcept>;
template class std::reference_wrapper<int>;
template class std::boyer_moore_searcher<std::string::iterator>;
int main() { puts("ok"); }
