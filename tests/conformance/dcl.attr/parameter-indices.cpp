// [dcl.attr.grammar]/5 (WP-4467): Clang's parameter-index conventions.
//@ std: c++23
//@ verify
//@ args: -ferror-limit=0

template<class T> struct X {
  __attribute__((argument_with_type_tag(mpi, 1, 2))) int bad(void*, int); // expected-error {{'argument_with_type_tag' attribute is invalid for the implicit this argument}}
  __attribute__((argument_with_type_tag(mpi, 2, 3))) int good(void*, int);
  int out(void*, int);
  static int stat(void*, int);
};
template<class T> __attribute__((pointer_with_type_tag(mpi, 1, 2))) int X<T>::out(void*, int) { return 0; } // expected-error {{'pointer_with_type_tag' attribute is invalid for the implicit this argument}}
template<class T> __attribute__((pointer_with_type_tag(mpi, 1, 2))) int X<T>::stat(void*, int) { return 0; } // expected-error {{'pointer_with_type_tag' attribute is invalid for the implicit this argument}}
struct Static {
  __attribute__((pointer_with_type_tag(mpi, 1, 2))) static int in(void*, int);
};

__attribute__((pointer_with_type_tag(mpi, 1, 2))) int absent(); // expected-error {{'pointer_with_type_tag' attribute parameter 2 is out of bounds}}
__attribute__((pointer_with_type_tag(mpi, 1, 2))) int not_pointer(int, int); // expected-error {{'pointer_with_type_tag' attribute only applies to pointer arguments}}
__attribute__((argument_with_type_tag(mpi, 1, 0))) int bad_tag(void*, int); // expected-error {{'argument_with_type_tag' attribute parameter 3 is out of bounds}}
__attribute__((argument_with_type_tag(mpi, 1.5, 2))) int fractional(void*, int); // expected-error {{'argument_with_type_tag' attribute requires parameter 2 to be an integer constant}}
template<int N> __attribute__((argument_with_type_tag(mpi, N, 2))) int dependent(void*, int); // expected-error {{'argument_with_type_tag' attribute requires parameter 2 to be an integer constant}}
__attribute__((pointer_with_type_tag(mpi, 1, 8))) int variadic_tag(void*, ...);
__attribute__((argument_with_type_tag(mpi, 9, 8))) int variadic_arg(void*, ...);
__attribute__((pointer_with_type_tag(mpi, 2, 8))) int variadic_pointer(void*, ...); // expected-error {{'pointer_with_type_tag' attribute only applies to pointer arguments}}
__attribute__((nonnull(2))) void variadic_nonnull(int, ...);

__attribute__((format_arg(0))) const char *fmt_arg(const char*); // expected-error {{'format_arg' attribute parameter 1 is out of bounds}}
__attribute__((format_arg(1))) int fmt_arg_ret(const char*); // expected-error {{function does not return string type}}
__attribute__((format(printf, 2, 3))) void fmt_var(const char*, ...); // expected-error {{'format' attribute parameter 2 is out of bounds}}
__attribute__((format(printf, 1, 3))) void fmt_args(const char*, ...); // expected-error {{'format' attribute parameter 3 is out of bounds}}
__attribute__((format(printf, 1, 99))) void fmt_fixed(const char*, int); // expected-warning {{GCC requires a function with the 'format' attribute to be variadic}}
__attribute__((format(printf, 2, 1))) void fmt_order(int, const char*); // expected-warning {{GCC requires a function with the 'format' attribute to be variadic}} expected-error {{'format' attribute parameter 3 is out of bounds}}
__attribute__((alloc_align(2))) void *bad_alloc_align(unsigned); // expected-error {{'alloc_align' attribute parameter 1 is out of bounds}}

__attribute__((ownership_takes(malloc, 2))) void bad_owns(void*); // expected-error {{'ownership_takes' attribute parameter 1 is out of bounds}}
__attribute__((ownership_holds(malloc, 1, 3))) void bad_holds(void*, void*); // expected-error {{'ownership_holds' attribute parameter 2 is out of bounds}}
__attribute__((ownership_returns(malloc, 1))) void *bad_returns(void*); // expected-error {{'ownership_returns' attribute only applies to integer arguments}}

__attribute__((callback(1, -1))) void unknown_payload(void (*cb)(int));
__attribute__((callback(cb, __))) void named_unknown_payload(void (*cb)(int));
__attribute__((callback(1, 0))) void no_object(void (*cb)(int)); // expected-error {{'callback' argument at position 2 references unavailable implicit 'this'}}
__attribute__((callback(-1))) void missing_callee(void (*cb)()); // expected-error {{'callback' attribute specifies invalid callback callee}}
__attribute__((callback(1, 3))) void variadic_callback(void (*cb)(int), int, ...); // expected-error {{'callback' attribute parameter 2 is out of bounds}}
__attribute__((callback(1, 2))) void variadic_callee(void (*cb)(int, ...), int); // expected-error {{'callback' attribute callee may not be variadic}}
struct Callback {
  __attribute__((callback(cb, this))) void member(void (*cb)(Callback*));
  __attribute__((callback(1, 0))) void numeric(void (*cb)(Callback*));
  __attribute__((callback(2, 0))) void out(void (*cb)(Callback*)); // expected-error {{'callback' attribute parameter 1 is out of bounds}}
  __attribute__((xray_log_args(1))) void count();
};
__attribute__((swift_async(not_swift_private, 0))) void swift_index(int); // expected-error {{'swift_async' attribute parameter 2 is out of bounds}}
__attribute__((swift_async(swift_private, 1))) void swift_handler(int); // expected-error {{'swift_async' completion handler parameter must have block type returning 'void', type here is 'int'}}
