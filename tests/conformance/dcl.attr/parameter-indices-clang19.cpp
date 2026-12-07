// [dcl.attr.grammar]/5 (WP-4467): Clang 19's attribute index numbering.
//@ std: c++23
//@ requires: clang<22
//@ verify

struct X {
  [[clang::argument_with_type_tag(mpi, 1, 2)]] int tagged(this X&, int); // expected-error {{'argument_with_type_tag' attribute is invalid for the implicit this argument}}
  [[gnu::format(printf, 1, 0)]] void fmt(this X&, const char*); // expected-error {{format attribute cannot specify the implicit this argument as the format string}}
  [[gnu::alloc_size(1)]] void *alloc(this X&, unsigned); // expected-error {{'alloc_size' attribute is invalid for the implicit this argument}}
};
[[clang::xray_log_args(10)]] void count(int, ...);
