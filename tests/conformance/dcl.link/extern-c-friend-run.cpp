// [dcl.link]/4, /6 (WP-3922): a friend function declared inside a class in
// an `extern "C"` block has C language linkage and chains with an `extern "C"`
// declaration of the same name in another namespace in either order. A friend
// in a class outside `extern "C"` stays distinct (control).
//@ expect: run
//@ strict-diags
//@ exit: 0
namespace a { extern "C" { struct S { friend int cf(S); }; } }
namespace b { extern "C" int cf(a::S) { return 11; } }

namespace a2 { extern "C" { struct S2 { friend int cf_p(int); }; } }
namespace b2 { extern "C" int cf_p(int x) { return x + 1; } }

namespace b3 { extern "C" int cf2(int x) { return x + 2; } }
namespace a3 { extern "C" { struct S3 { friend int cf2(int); }; } }

namespace a4 { extern "C" { struct S4 { friend int cf3(int x) { return x + 3; } }; } }
namespace b4 { extern "C" int cf3(int); }

// Control: friend outside `extern "C"` does not chain with `extern "C"` entity.
namespace nc1 { struct NonC { friend int non_c(NonC) { return 40; } }; }
namespace nc2 { extern "C" int non_c(nc1::NonC) { return 50; } }

int main() {
  a::S s{};
  nc1::NonC n{};
  int r = cf(s) + b2::cf_p(20) + b3::cf2(30) + b4::cf3(40) + non_c(n) + nc2::non_c(n);
  return r == (11 + 21 + 32 + 43 + 40 + 50) ? 0 : 1;
}
