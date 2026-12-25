// Explicit instantiations compile every member of the templates, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: ok
#include <cstdio>
#include <iterator>
#include <iostream>
template class std::reverse_iterator<int *>;
template class std::move_iterator<int *>;
template class std::common_iterator<std::counted_iterator<int *>, std::default_sentinel_t>;
template class std::istream_iterator<int>;
template class std::ostream_iterator<int>;
template class std::istreambuf_iterator<char>;
int main() { puts("ok"); }
