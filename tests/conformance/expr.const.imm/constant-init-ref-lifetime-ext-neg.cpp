// [expr.const]/15, [expr.const]/18, [class.temporary]/6:
// Negative controls for reference bindings to `(*&ce)(...)` and `&ce`:
// non-static local references to temporaries or locals, non-constant
// initializers on static/namespace/thread_local references or scalars,
// `thread_local` references to lifetime-extended temporaries, references to
// temporaries with non-trivial destruction, and references binding a pointer
// or reference to an immediate function must all remain ill-formed.
//@ verify
//@ std: c++23
//@ args: -ferror-limit=0

consteval int ce(int x) { return x; } // expected-note 13 {{declared here}}
consteval int &id_ref(int &x) { return x; } // expected-note {{declared here}}

struct NonTrivial {
  int x;
  constexpr ~NonTrivial() {}
};
consteval NonTrivial mk_nt(int x) { return {x}; } // expected-note {{declared here}}

int runtime_x = 3;

// Non-static local reference to temporary or local object.
void local_temp() {
  const int &r = (*&ce)(7); // expected-error {{cannot take address of consteval function 'ce' outside of an immediate invocation}}
  (void)r;
}

void local_ref_to_local() {
  int a = 1;
  int &r = (*&id_ref)(a); // expected-error {{cannot take address of consteval function 'id_ref' outside of an immediate invocation}}
  (void)r;
}

// Non-constant initializers on static, namespace, block-static, and thread_local references.
const int &bad_ns = (*&ce)(runtime_x); // expected-error {{cannot take address of consteval function 'ce' outside of an immediate invocation}}
static const int &bad_static = (*&ce)(runtime_x); // expected-error {{cannot take address of consteval function 'ce' outside of an immediate invocation}}
thread_local const int &bad_tls_nonconst = (*&ce)(runtime_x); // expected-error {{cannot take address of consteval function 'ce' outside of an immediate invocation}}
void block_static_nonconst(int x) {
  static const int &bad = (*&ce)(x); // expected-error {{cannot take address of consteval function 'ce' outside of an immediate invocation}}
  (void)bad;
}

// thread_local references bound to lifetime-extended temporaries (thread storage, not a constant expression).
thread_local const int &bad_tls_temp = (*&ce)(9); // expected-error {{cannot take address of consteval function 'ce' outside of an immediate invocation}}
const int *block_tls_temp() {
  thread_local const int &tr = (*&ce)(10); // expected-error {{cannot take address of consteval function 'ce' outside of an immediate invocation}}
  return &tr;
}

// Reference binding a pointer or reference to an immediate function (not a permitted constant result).
static int (*const &bad_fn_ptr)(int) = &ce; // expected-error {{cannot take address of consteval function 'ce' outside of an immediate invocation}}
static auto &&bad_auto_rref = &ce; // expected-error {{cannot take address of consteval function 'ce' outside of an immediate invocation}}
static int (&bad_fn_ref)(int) = ce; // expected-error {{cannot take address of consteval function 'ce' outside of an immediate invocation}}

// Lifetime-extended temporary with non-trivial destruction cannot be a constant expression result.
static const NonTrivial &bad_nt = (*&mk_nt)(7); // expected-error {{cannot take address of consteval function 'mk_nt' outside of an immediate invocation}}

// Non-constant scalar static initializer via `(*&ce)(runtime_x)`.
static int bad_scalar = (*&ce)(runtime_x); // expected-error {{cannot take address of consteval function 'ce' outside of an immediate invocation}}

// Non-constant constexpr / constinit reference initializers still diagnose both.
constinit const int &bad_constinit = (*&ce)(runtime_x); // expected-error {{variable does not have a constant initializer}} expected-note {{required by 'constinit' specifier here}} expected-note {{read of non-const variable 'runtime_x' is not allowed in a constant expression}} expected-error {{cannot take address of consteval function 'ce' outside of an immediate invocation}}
// expected-note@21 {{declared here}}
constexpr const int &bad_constexpr = (*&ce)(runtime_x); // expected-error {{constexpr variable 'bad_constexpr' must be initialized by a constant expression}} expected-note {{read of non-const variable 'runtime_x' is not allowed in a constant expression}} expected-error {{cannot take address of consteval function 'ce' outside of an immediate invocation}}
// expected-note@21 {{declared here}}
