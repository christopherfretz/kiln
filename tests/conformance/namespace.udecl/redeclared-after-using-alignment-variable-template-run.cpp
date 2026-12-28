// [dcl.align]/6: `alignof` of a variable template's specialization found through a
// using-declaration is the specialization's, of the primary template and of a
// partial specialization, not that of the declaration the using-declaration
// named (WP-5941).
//@ expect: run
//@ args: -Wno-gnu-alignof-expression
//@ stdout: 4 8 32
extern "C" int printf(const char *, ...);
namespace p {
template <class T> alignas(T) extern char v;
template <class T> alignas(T) char v = 0;
template <class T> alignas(32) char v<T *> = 0;
} // namespace p
namespace q {
using p::v;
}
int main() {
  printf("%d %d %d\n", (int)alignof(q::v<int>), (int)alignof(q::v<long long>), (int)alignof(q::v<int *>));
}
