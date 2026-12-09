// [namespace.udir]/1, [class.mem.general]/1 (WP-4931): a using-directive is
// not a member-declaration; `using namespace` inside a class, struct, union,
// class template, local class, or anonymous struct/union (plain, attributed,
// or templated) is rejected with `'using namespace' is not allowed in classes`
// at `using`, while namespace-scope, block-scope (including member function
// bodies), and other class-scope `using` forms remain accepted.
//@ std: c++23
//@ verify
//@ args: -ferror-limit=0

namespace N { int x = 1; }
namespace A { namespace B { int y = 2; } }
enum class E { a };
struct Base { int m; };
struct [[deprecated]] Dep {};

// Plain, attributed, qualified, trailing-attributed, and templated forms in a class.
struct C {
  using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  [[]] using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  [[maybe_unused]] using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  [[nodiscard]] using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  [[deprecated]] using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  [[unknown_q]] using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  alignas(8) using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  alignas(0) using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  [[maybe_unused]] [[unknown_q]] using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  alignas(8) [[unknown_q]] using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  [[unknown_q]] alignas(8) using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  using namespace N [[maybe_unused]]; // expected-error {{'using namespace' is not allowed in classes}}
  using namespace N [[unknown_q]]; // expected-error {{'using namespace' is not allowed in classes}}
  using namespace N __attribute__((unused)); // expected-error {{'using namespace' is not allowed in classes}}
  using namespace ::N; // expected-error {{'using namespace' is not allowed in classes}}
  using namespace A::B; // expected-error {{'using namespace' is not allowed in classes}}
  using namespace NoSuchNs; // expected-error {{'using namespace' is not allowed in classes}}
  template<class T> using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  template<class T> [[]] using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  template<class T> [[maybe_unused]] using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  template<class T> [[unknown_q]] using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  template<class T> alignas(8) using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  template<class T> template<class U> using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  template<class T> requires true using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  template<class T = Dep> using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  template<> using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  template<> [[unknown_q]] using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  __extension__ using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  int after;
};

// Recovery at `}` when `;` is missing.
struct MissingSemi {
  using namespace N // expected-error {{'using namespace' is not allowed in classes}}
};

// Class template (uninstantiated and instantiated).
template<class U>
struct TC {
  using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  [[]] using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  [[unknown_q]] using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  alignas(U) using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  template<class T> using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  template<class T> [[unknown_q]] using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  int after;
};
TC<int> tc;

// Local classes inside plain function and function template.
void local_fn() {
  struct LC {
    using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
    [[]] using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
    template<class T> using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  };
}

template<class T>
void local_tmpl_fn() {
  struct LC {
    using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
    template<class U> using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  };
}

// Union, nested class, and anonymous struct/union.
union U {
  using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  [[]] using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  template<class T> using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  int a;
};

struct Outer {
  struct Inner {
    using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
  };
  union {
    using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
    int u;
  };
  struct {
    using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
    int s;
  };
};

// Positive controls: member function block scope, namespace scope, block scope,
// and valid class-scope `using` forms stay accepted.
struct Ok : Base {
  using Base::m;
  using enum E;
  using Alias = int;
  template<class T> using AliasT = T;

  int f() {
    using namespace N;
    return x;
  }

  int lam = [] {
    using namespace N;
    return x;
  }();

  void nested_local() {
    struct LocalInMethod {
      using namespace N; // expected-error {{'using namespace' is not allowed in classes}}
    };
  }
};

namespace PosNs {
  using namespace N;
  int use_ns() { return x; }
}

int block_ok() {
  using namespace N;
  return x;
}

// Recovery check: members after rejected using-directives remain declared.
int use_recovered(C c) { return c.after + tc.after; }

// Namespace-scope templated using-directive still emits the template error.
template<class T> using namespace N; // expected-error {{cannot template a using directive}}
