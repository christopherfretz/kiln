// The object holds the value a read by name folds: read here through its address.
extern "C" int printf(const char *, ...);
#define B (1.0 / 0.0 > 0 ? (__builtin_is_constant_evaluated() ? 1000 : 5000) : 0)
int read(const int *p) { return *p; }
extern const int a_namespace;
const int a_namespace = B;
struct S { static const int a_member; static inline const int a_inline = B; };
const int S::a_member = B;
template <class T> const int a_template = B;
const int *local() { static const int a_local = B; return &a_local; }
int main() {
  printf("%d %d %d %d %d\n", read(&a_namespace), read(local()), read(&S::a_member), read(&S::a_inline),
         read(&a_template<int>));
}
