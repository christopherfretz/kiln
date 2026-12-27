// A program that uses <type_traits> of libstdc++, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: 1111111011
//@ stdout: 2 1 0
#include <cstdio>
#include <type_traits>
struct A {
  int i;
};
union U {
  int i;
};
enum E : short {};
struct V {
  virtual void f() = 0;
};
template <class T> using R = std::invoke_result_t<T, int>;
int main() {
  printf("%d%d%d%d%d%d%d%d%d%d\n", std::is_trivially_copyable_v<A>, std::is_union_v<U>,
         std::is_abstract_v<V>, std::is_same_v<std::underlying_type_t<E>, short>,
         std::is_same_v<R<long (*)(int)>, long>, std::is_nothrow_convertible_v<int, long>,
         std::is_same_v<std::common_type_t<int, double>, double>, std::is_scoped_enum_v<E>,
         (int)std::is_same_v<std::make_unsigned_t<E>, unsigned short>, std::is_aggregate_v<A>);
  printf("%zu %d %d\n", std::rank_v<int[2][3]>,
         (int)std::reference_constructs_from_temporary_v<const int &, long>,
         (int)std::is_layout_compatible_v<int, unsigned>);
}
