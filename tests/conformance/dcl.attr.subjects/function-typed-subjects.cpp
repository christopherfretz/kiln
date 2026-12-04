// [dcl.attr.grammar]/5 (WP-4307): clang's "non-K&R-style functions"
// subject (`argument_with_type_tag`, `pointer_with_type_tag`,
// `ownership_holds` / `_takes` / `_returns`, `format_arg`) looks through a
// declaration's function pointer or reference type, or a typedef's, so
// these attributes are accepted on function-typed variables, fields,
// parameters, typedefs and aliases; `sentinel` is accepted on a variable
// or parameter of function pointer type. Also in a system header.
//@ verify
//@ args: -Wall -Wextra -Wsystem-headers -isystem %{test_dir}/Inputs
#include <function_typed_attrs.h>

// expected-no-diagnostics
void f(const char *, int, int, ...);

void (*fp)(const char *, int, int, ...) __attribute__((pointer_with_type_tag(mpi, 1, 2)));
[[clang::argument_with_type_tag(mpi, 1, 2)]] void (*fp2)(const char *, int, int, ...);
typedef void ft(const char *, int, int, ...) __attribute__((argument_with_type_tag(mpi, 1, 2)));
typedef void (*ftp)(const char *, int, int, ...) __attribute__((pointer_with_type_tag(mpi, 1, 2)));
using fa __attribute__((argument_with_type_tag(mpi, 1, 2))) = void(const char *, int, int, ...);
using fpa [[clang::pointer_with_type_tag(mpi, 1, 2)]] = void (*)(const char *, int, int, ...);
struct S {
  void (*m)(const char *, int, int, ...) __attribute__((pointer_with_type_tag(mpi, 1, 2)));
  [[clang::argument_with_type_tag(mpi, 1, 2)]] static void (*s)(const char *, int, int, ...);
  void (&r)(const char *, int, int, ...) __attribute__((argument_with_type_tag(mpi, 1, 2)));
};
void g(void (*p)(const char *, int, int, ...) __attribute__((argument_with_type_tag(mpi, 1, 2))));
void g2([[clang::pointer_with_type_tag(mpi, 1, 2)]] void (&p)(const char *, int, int, ...));
void (&fr)(const char *, int, int, ...) __attribute__((pointer_with_type_tag(mpi, 1, 2))) = f;
void h() {
  void (*l)(const char *, int, int, ...) __attribute__((pointer_with_type_tag(mpi, 1, 2))) = f;
  (void)l;
}

void *(*fo)(int) __attribute__((ownership_returns(kmod)));
[[clang::ownership_returns(kmod)]] void *(*fo2)(int);
void (*fh)(void *) __attribute__((ownership_holds(kmod, 1)));
void (*ftk)(void *) __attribute__((ownership_takes(kmod, 1)));
typedef void *(*alloc_t)(int) __attribute__((ownership_returns(kmod)));
using free_t [[clang::ownership_takes(kmod, 1)]] = void (*)(void *);
struct H { void (*hold)(void *) __attribute__((ownership_holds(kmod, 1))); };

const char *(*fmt)(const char *) __attribute__((format_arg(1)));
[[gnu::format_arg(1)]] const char *(*fmt2)(const char *);
typedef const char *fmt_t(const char *) __attribute__((format_arg(1)));
void fmt_user([[gnu::format_arg(1)]] const char *(*p)(const char *));

void (*fs)(const char *, ...) __attribute__((sentinel));
[[gnu::sentinel]] void (*fs2)(const char *, ...);
void k(void (*p)(const char *, ...) __attribute__((sentinel)));
void k2([[gnu::sentinel]] void (*p)(const char *, ...));
void k3() {
  [[gnu::sentinel]] void (*q)(const char *, ...) = nullptr;
  (void)q;
}
