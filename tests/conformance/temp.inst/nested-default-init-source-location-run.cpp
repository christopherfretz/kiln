// [temp.inst]/11, [support.srcloc.cons]/2, spec/ast.md §5.8 "Position"
// (WP-5852, WP-5556): what a class template's default member initializer or
// a function template's default argument computes from a source location is
// the use's, where it is instantiated on its own and inside another default
// initializer: the bound of an array new-expression, whose elements after
// the list are zero (the class's allocation function fills with ones), and
// an index of __builtin_offsetof (as with clang 19 and 22; GCC gives the
// one where it is written).
//@ expect: run
//@ std: c++20
//@ stdout: 0 2 0 2 0 2 0 2 0 2
namespace std {
struct source_location {
  struct __impl {
    const char *_M_file_name, *_M_function_name;
    unsigned _M_line, _M_column;
  };
  static consteval int line(const __impl *at = __builtin_source_location()) { return (int)at->_M_line; }
};
} // namespace std
#define LINE std::source_location::line()
extern "C" int printf(const char *, ...);
extern "C" void free(void *) noexcept;
extern "C" void *malloc(__SIZE_TYPE__);
template <int> struct Int {
  int v;
  void *operator new[](__SIZE_TYPE__ n) { return __builtin_memset(malloc(n), 1, n); }
  void operator delete[](void *p) { free(p); }
};
struct Six { char v[6]; };
template <class T> struct New { T *p = new T[LINE < 100 ? 2 : 4]{{1}, {2}}; };
template <class T> struct Off { int i = (int)__builtin_offsetof(Six, v[LINE < 100 ? (int)sizeof(T) : 2]); };
template <class T> int new_arg(T, T *p = new T[LINE < 100 ? 2 : 4]{{1}, {2}}) { return p[3].v; }
template <class T> int off_arg(T, int i = (int)__builtin_offsetof(Six, v[LINE < 100 ? (int)sizeof(T) : 2])) { return i; }
#line 100
struct Member { New<Int<0>> n{}; Off<Int<0>> o{}; };
int argument(New<Int<0>> n = {}, Off<Int<0>> o = {}) { return n.p[3].v * 10 + o.i; }
struct Argument { int n = new_arg(Int<0>{}); int o = off_arg(Int<0>{}); };
int main() {
  Member m{};
  int a = argument();
  Argument g{};
  printf("%d %d %d %d ", m.n.p[3].v, m.o.i, a / 10, a % 10);
  printf("%d %d %d %d ", g.n, g.o, new_arg(Int<1>{}), off_arg(Int<1>{}));
  printf("%d %d\n", New<Int<1>>{}.p[3].v, Off<Int<1>>{}.i);
}
