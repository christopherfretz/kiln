// C17 6.7.6.3 (WP-4467): parameter index checks on non-prototype subjects.
//@ std: c17
//@ verify

__attribute__((pointer_with_type_tag(mpi, 1, 2))) int tag(); // expected-error {{'pointer_with_type_tag' attribute only applies to non-K&R-style functions}}
__attribute__((alloc_size(1))) void *allocate(); // expected-warning {{'alloc_size' attribute only applies to non-K&R-style functions}}
__attribute__((nonnull(1))) void not_null(); // expected-warning {{'nonnull' attribute only applies to functions, methods, and parameters}}
__attribute__((format_arg(1))) const char *arg(); // expected-warning {{'format_arg' attribute only applies to Objective-C methods and non-K&R-style functions}}
__attribute__((format(printf, 1, 0))) void fmt(); // expected-warning {{'format' attribute only applies to Objective-C methods, blocks, and non-K&R-style functions}}
__attribute__((ownership_takes(malloc, 1))) void drop(); // expected-warning {{'ownership_takes' attribute only applies to non-K&R-style functions}}
__attribute__((callback(1))) void cb(); // expected-error {{'callback' attribute parameter 1 is out of bounds}}

__attribute__((argument_with_type_tag(mpi, 1, 2))) int tagged(void *, int);
__attribute__((format_arg(1))) const char *argp(const char *);
