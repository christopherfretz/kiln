template <class T> struct [[clang::no_specializations("do not")]] trait { static constexpr int v = 0; };
template <> struct trait<int> { static constexpr int v = 1; };
int a[trait<int>::v];
#if __has_cpp_attribute(clang::no_specializations)
int has_attr;
#endif
