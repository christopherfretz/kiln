// [dcl.attr.grammar]/5 (WP-4467): Clang 22's attribute index numbering.
//@ std: c++23
//@ requires: clang>=22
//@ verify

struct X {
  [[clang::argument_with_type_tag(mpi, 1, 2)]] int tagged(this X&, int);
  [[clang::pointer_with_type_tag(mpi, 1, 2)]] int ptr_tag(this X&, int); // expected-error {{'clang::pointer_with_type_tag' attribute only applies to pointer arguments}}
  [[clang::argument_with_type_tag(mpi, 1, 2)]] int implicit_tagged(void*, int); // expected-error {{'clang::argument_with_type_tag' attribute is invalid for the implicit this argument}}
  [[gnu::format(printf, 1, 0)]] void fmt(this X&, const char*); // expected-error {{format argument not a string type}}
  [[gnu::format(printf, 3, 0)]] void fmt_bounds(this X&, const char*); // expected-error {{'gnu::format' attribute parameter 2 is out of bounds}}
  [[gnu::alloc_size(1)]] void *alloc(this X&, unsigned); // expected-error {{'gnu::alloc_size' attribute argument may only refer to a function parameter of integer type}}
  [[gnu::alloc_size(1)]] void *implicit_alloc(unsigned); // expected-error {{'gnu::alloc_size' attribute is invalid for the implicit this argument}}
};
[[gnu::format_matches(printf, 2, "%d")]] void fmt_match(const char*, ...); // expected-error {{'gnu::format_matches' attribute parameter 2 is out of bounds}}
[[gnu::format_arg(2)]] const char *fmt_arg(const char*, ...); // expected-error {{'gnu::format_arg' attribute parameter 1 is out of bounds}}
[[clang::ownership_takes(malloc, 2)]] void variadic_owner(void*, ...); // expected-error {{'clang::ownership_takes' attribute parameter 1 is out of bounds}}
[[clang::xray_log_args(10)]] void count(int, ...); // expected-error {{'clang::xray_log_args' attribute parameter 1 is out of bounds}}
[[clang::callback(1, 2)]] void bad_cb(void (*cb)(int, double), int); // expected-error {{'clang::callback' attribute references function of type 'void (int, double)' which expects 2 arguments but attribute specifies 1 parameter index argument}}
void deallocate(void *, int);
[[gnu::malloc(deallocate, 3)]] void *bad_dealloc(); // expected-error {{'gnu::malloc' attribute parameter 2 is out of bounds}}
[[gnu::malloc(deallocate, 2)]] void *bad_dealloc_type(); // expected-error {{'malloc' argument '2' refers to non-pointer type 'int' of 'deallocate'}}
[[gnu::malloc(deallocate, 1)]] void *known_dealloc(); // expected-warning {{'gnu::malloc' attribute ignored because Clang does not yet support this attribute signature}}
