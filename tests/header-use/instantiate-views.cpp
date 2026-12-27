// Explicit instantiations compile every member of the templates, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: ok
#include <cstdio>
#include <ranges>
#include <vector>
#include <istream>
using V = std::ranges::ref_view<std::vector<int>>;
using Pd = bool (*)(int);
using Fn = int (*)(int);
using Rl = bool (*)(int, int);
namespace r = std::ranges;
template class r::ref_view<std::vector<int>>;
template class r::owning_view<std::vector<int>>;
template class r::take_view<V>;
template class r::take_while_view<V, Pd>;
template class r::drop_view<V>;
template class r::drop_while_view<V, Pd>;
template class r::join_view<r::ref_view<std::vector<std::vector<int>>>>;
template class r::join_with_view<r::ref_view<std::vector<std::vector<int>>>, r::single_view<int>>;
template class r::split_view<V, r::single_view<int>>;
template class r::lazy_split_view<V, r::single_view<int>>;
template class r::common_view<r::take_while_view<V, Pd>>;
template class r::zip_view<V, V>;
template class r::zip_transform_view<Rl, V, V>;
template class r::adjacent_view<V, 2>;
template class r::adjacent_transform_view<V, Rl, 2>;
template class r::chunk_view<V>;
template class r::slide_view<V>;
template class r::chunk_by_view<V, Rl>;
template class r::stride_view<V>;
template class r::repeat_view<int>;
template class r::as_const_view<V>;
template class r::as_rvalue_view<V>;
template class r::basic_istream_view<int, char>;
template class r::subrange<int *>;
template class r::single_view<int>;
template class r::empty_view<int>;
int main() { puts("ok"); }
