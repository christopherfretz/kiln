// Uses of template-redecl-vars.h; `alignof` of each specialization.
#define CHECK(n, ...) static_assert(alignof(__VA_ARGS__) == n)
#pragma clang diagnostic ignored "-Wgnu-alignof-expression"
CHECK(64, align_first<int>);
CHECK(32, align_dep<int>);
CHECK(4, align_later<int>);
CHECK(8, align_both<int>);
CHECK(64, only<int>);
CHECK(32, align_first<int *>);
CHECK(4, align_first<short>);
CHECK(32, align_first<char>);
CHECK(64, tls_first<int>);
CHECK(64, S::decl<int>);
CHECK(64, S::both<int>);
CHECK(64, O<int>::decl<int>);
#undef CHECK
int *uses[] = {&align_first<int>, &align_dep<int>, &section_first<int>, &weak_first<int>,
               &align_later<int>, &align_both<int>, &used_later<int>, &only<int>,
               &align_first<int *>, &align_first<short>, &section_first<short>,
               &align_first<char>, &S::decl<int>, &S::def<int>, &S::both<int>,
               &S::strict<int>, &S::sect<int>, &O<int>::decl<int>, &O<int>::def<int>,
               &S::sect_both<int>};
const int *used_decl_use = &used_decl<int>;
int tls() { return tls_first<int> + model_first<int>; }
