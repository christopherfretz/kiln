// clang emits an explicit instantiation where it stands, also inside a namespace or a linkage specification: its
// locals start at run time when what they name is defined next. An ordinary function waits for the end of the block.
constexpr int late();
namespace N {
template <class T> int *function() { static int function_m = late(); return &function_m; }
template int *function<int>();
template <class T> inline int *inline_function() { static thread_local int thread_m = late(); return &thread_m; }
template int *inline_function<int>();
template <class T> struct S { int *g() { static int member_m = late(); return &member_m; } };
template int *S<int>::g();
template struct S<long>;
namespace Q {
template <class T> int *declared() { static int declared_m = late(); return &declared_m; }
extern template int *declared<int>();
inline int *use() { return declared<int>(); }
template int *declared<int>();
}
int *ordinary() { static int ordinary_m = late(); return &ordinary_m; }
}
extern "C++" {
template <class T> int *linkage() { static int linkage_m = late(); return &linkage_m; }
template int *linkage<int>();
constexpr int late2();
template <class T> int *after() { static int after_m = late2(); return &after_m; }
constexpr int late2() { return 1; }
template int *after<int>();
}
namespace N {
constexpr int in_block();
template <class T> int *block() { static int block_m = in_block(); return &block_m; }
template int *block<int>();
int *plain() { static int plain_m = in_block(); return &plain_m; }
constexpr int in_block() { return 5; }
}
constexpr int late() { return 5; }
int main() { return *N::function<int>() + *N::plain() + *linkage<int>() + *after<int>(); }
